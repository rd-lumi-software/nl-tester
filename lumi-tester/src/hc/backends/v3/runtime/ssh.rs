use super::profile::V3Ssh;
use super::types::validate_remote_log_path;
use ssh2::{CheckResult, KnownHostFileKind, Session};
use std::io::{self, Read};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;
use thiserror::Error;

pub const MAX_LOG_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFileData {
    pub bytes: Vec<u8>,
    pub truncated: bool,
}

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum LogReadError {
    #[error("remote log path is invalid")]
    InvalidPath,
    #[error("remote log byte limit is invalid")]
    InvalidLimit,
    #[error("SSH configuration is incomplete")]
    MissingConfiguration,
    #[error("SSH configuration value is invalid")]
    InvalidConfiguration,
    #[error("SSH connection timed out")]
    Timeout,
    #[error("SSH host key verification failed")]
    HostKeyRejected,
    #[error("SSH public key authentication failed")]
    AuthenticationFailed,
    #[error("remote log file could not be read")]
    RemoteReadFailed,
    #[error("SSH/SFTP operation failed")]
    TransportFailed,
}

pub trait LogFileReader: Send + Sync {
    fn read_log(&self, path: &str, max_bytes: u64) -> Result<LogFileData, LogReadError>;

    fn text_secrets(&self) -> Vec<String> {
        Vec::new()
    }
}

pub trait SftpTransport: Send + Sync {
    fn read_bounded(
        &self,
        config: &V3Ssh,
        remote_path: &str,
        max_bytes: u64,
    ) -> Result<LogFileData, LogReadError>;

    fn text_secrets(&self, _config: &V3Ssh) -> Vec<String> {
        Vec::new()
    }
}

pub struct RestrictedLogReader<T> {
    config: V3Ssh,
    transport: T,
}

impl<T> RestrictedLogReader<T> {
    pub fn new(config: V3Ssh, transport: T) -> Result<Self, LogReadError> {
        if config.max_log_bytes == 0 || config.max_log_bytes > MAX_LOG_BYTES {
            return Err(LogReadError::InvalidLimit);
        }
        if config.timeout_ms == 0 {
            return Err(LogReadError::InvalidConfiguration);
        }
        Ok(Self { config, transport })
    }
}

impl<T: SftpTransport> LogFileReader for RestrictedLogReader<T> {
    fn read_log(&self, path: &str, max_bytes: u64) -> Result<LogFileData, LogReadError> {
        validate_remote_log_path(path).map_err(|_| LogReadError::InvalidPath)?;
        if max_bytes == 0 || max_bytes > self.config.max_log_bytes {
            return Err(LogReadError::InvalidLimit);
        }
        self.transport.read_bounded(&self.config, path, max_bytes)
    }

    fn text_secrets(&self) -> Vec<String> {
        self.transport.text_secrets(&self.config)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Ssh2SftpTransport;

impl SftpTransport for Ssh2SftpTransport {
    fn read_bounded(
        &self,
        config: &V3Ssh,
        remote_path: &str,
        max_bytes: u64,
    ) -> Result<LogFileData, LogReadError> {
        validate_remote_log_path(remote_path).map_err(|_| LogReadError::InvalidPath)?;
        if max_bytes == 0 || max_bytes > config.max_log_bytes || max_bytes > MAX_LOG_BYTES {
            return Err(LogReadError::InvalidLimit);
        }

        let host = required_env_value(&config.host_env)?;
        let port = required_env_value(&config.port_env)?
            .parse::<u16>()
            .map_err(|_| LogReadError::InvalidConfiguration)?;
        let username = required_env_value(&config.username_env)?;
        let private_key_path = PathBuf::from(required_env_value(&config.private_key_path_env)?);
        let passphrase_file_path =
            PathBuf::from(required_env_value(&config.passphrase_file_path_env)?);
        let known_hosts_path = PathBuf::from(required_env_value(&config.known_hosts_path_env)?);
        let timeout = Duration::from_millis(config.timeout_ms);
        let address = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|_| LogReadError::TransportFailed)?
            .next()
            .ok_or(LogReadError::TransportFailed)?;
        let stream = TcpStream::connect_timeout(&address, timeout).map_err(|error| {
            if error.kind() == io::ErrorKind::TimedOut {
                LogReadError::Timeout
            } else {
                LogReadError::TransportFailed
            }
        })?;
        stream
            .set_read_timeout(Some(timeout))
            .map_err(|_| LogReadError::TransportFailed)?;
        stream
            .set_write_timeout(Some(timeout))
            .map_err(|_| LogReadError::TransportFailed)?;

        let mut session = Session::new().map_err(|_| LogReadError::TransportFailed)?;
        session.set_timeout(config.timeout_ms.min(u32::MAX as u64) as u32);
        session.set_tcp_stream(stream);
        session
            .handshake()
            .map_err(|_| LogReadError::TransportFailed)?;

        verify_host_key(&session, &host, port, &known_hosts_path)?;

        let passphrase = std::fs::read_to_string(&passphrase_file_path)
            .map_err(|_| LogReadError::AuthenticationFailed)?;
        let passphrase = passphrase.trim_end_matches(['\r', '\n']);
        session
            .userauth_pubkey_file(&username, None, &private_key_path, Some(passphrase))
            .map_err(|_| LogReadError::AuthenticationFailed)?;
        if !session.authenticated() {
            return Err(LogReadError::AuthenticationFailed);
        }

        let sftp = session.sftp().map_err(|_| LogReadError::TransportFailed)?;
        let file = sftp
            .open(Path::new(remote_path))
            .map_err(|_| LogReadError::RemoteReadFailed)?;
        read_bounded(file, max_bytes)
    }

    fn text_secrets(&self, config: &V3Ssh) -> Vec<String> {
        let mut secrets = Vec::new();
        for (path_env, include_short_value) in [
            (&config.private_key_path_env, false),
            (&config.passphrase_file_path_env, true),
        ] {
            let Some(path) = std::env::var_os(path_env) else {
                continue;
            };
            let Ok(contents) = std::fs::read_to_string(path) else {
                continue;
            };
            secrets.extend(file_redaction_secrets(&contents, include_short_value));
        }
        secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
        secrets.dedup();
        secrets
    }
}

fn file_redaction_secrets(contents: &str, include_short_full_value: bool) -> Vec<String> {
    let mut secrets = Vec::new();
    if !contents.is_empty() {
        secrets.push(contents.to_owned());
    }
    let newline_stripped = contents.trim_end_matches(['\r', '\n']);
    if !newline_stripped.is_empty() && (include_short_full_value || newline_stripped.len() >= 8) {
        secrets.push(newline_stripped.to_owned());
    }
    secrets.extend(
        contents
            .lines()
            .filter(|line| line.len() >= 8)
            .map(str::to_owned),
    );
    secrets
}

fn required_env_value(name: &str) -> Result<String, LogReadError> {
    let value = std::env::var(name).map_err(|_| LogReadError::MissingConfiguration)?;
    if value.trim().is_empty() {
        return Err(LogReadError::MissingConfiguration);
    }
    Ok(value)
}

fn verify_host_key(
    session: &Session,
    host: &str,
    port: u16,
    known_hosts_path: &Path,
) -> Result<(), LogReadError> {
    let (key, _) = session.host_key().ok_or(LogReadError::HostKeyRejected)?;
    let mut known_hosts = session
        .known_hosts()
        .map_err(|_| LogReadError::HostKeyRejected)?;
    known_hosts
        .read_file(known_hosts_path, KnownHostFileKind::OpenSSH)
        .map_err(|_| LogReadError::HostKeyRejected)?;
    match known_hosts.check_port(host, port, key) {
        CheckResult::Match => Ok(()),
        _ => Err(LogReadError::HostKeyRejected),
    }
}

pub fn read_bounded<R: Read>(reader: R, max_bytes: u64) -> Result<LogFileData, LogReadError> {
    if max_bytes == 0 || max_bytes > MAX_LOG_BYTES {
        return Err(LogReadError::InvalidLimit);
    }
    let max = usize::try_from(max_bytes).map_err(|_| LogReadError::InvalidLimit)?;
    let probe_limit = max.checked_add(1).ok_or(LogReadError::InvalidLimit)?;
    let mut bytes = Vec::with_capacity(max.min(64 * 1024));
    reader
        .take(probe_limit as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            if error.kind() == io::ErrorKind::TimedOut {
                LogReadError::Timeout
            } else {
                LogReadError::RemoteReadFailed
            }
        })?;
    let truncated = bytes.len() > max;
    if truncated {
        bytes.truncate(max);
    }
    Ok(LogFileData { bytes, truncated })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::Cursor;

    #[derive(Default)]
    struct FakeTransport {
        files: HashMap<String, Vec<u8>>,
        failure: Option<LogReadError>,
        seen_paths: std::sync::Mutex<Vec<String>>,
    }

    impl SftpTransport for FakeTransport {
        fn read_bounded(
            &self,
            _config: &V3Ssh,
            remote_path: &str,
            max_bytes: u64,
        ) -> Result<LogFileData, LogReadError> {
            self.seen_paths
                .lock()
                .unwrap()
                .push(remote_path.to_string());
            if let Some(error) = self.failure {
                return Err(error);
            }
            let bytes = self
                .files
                .get(remote_path)
                .ok_or(LogReadError::RemoteReadFailed)?;
            read_bounded(Cursor::new(bytes), max_bytes)
        }
    }

    fn config() -> V3Ssh {
        V3Ssh {
            host_env: "TEST_HC_SSH_HOST".into(),
            port_env: "TEST_HC_SSH_PORT".into(),
            username_env: "TEST_HC_SSH_USERNAME".into(),
            private_key_path_env: "TEST_HC_SSH_PRIVATE_KEY_PATH".into(),
            passphrase_file_path_env: "TEST_HC_SSH_PASSPHRASE_FILE_PATH".into(),
            known_hosts_path_env: "TEST_HC_SSH_KNOWN_HOSTS_PATH".into(),
            timeout_ms: 1000,
            max_log_bytes: 16,
        }
    }

    #[test]
    fn reads_small_log_completely_and_truncates_at_the_configured_byte_limit() {
        let complete = read_bounded(Cursor::new(b"abc"), 4).unwrap();
        assert_eq!(complete.bytes, b"abc");
        assert!(!complete.truncated);

        let limited = read_bounded(Cursor::new(b"abcdef"), 4).unwrap();
        assert_eq!(limited.bytes, b"abcd");
        assert!(limited.truncated);
    }

    #[test]
    fn passphrase_file_redaction_keeps_newline_stripped_short_values() {
        let secrets = file_redaction_secrets("x7\n", true);
        assert!(secrets.iter().any(|secret| secret == "x7"));
    }

    #[test]
    fn rejects_non_absolute_and_traversal_paths_before_transport_access() {
        let transport = FakeTransport::default();
        let reader = RestrictedLogReader::new(config(), transport).unwrap();
        assert_eq!(
            reader.read_log("relative.log", 8),
            Err(LogReadError::InvalidPath)
        );
        assert_eq!(
            reader.read_log("/tmp/../etc/passwd", 8),
            Err(LogReadError::InvalidPath)
        );
    }

    #[test]
    fn preserves_sanitized_transport_failure_categories() {
        for error in [
            LogReadError::AuthenticationFailed,
            LogReadError::HostKeyRejected,
            LogReadError::Timeout,
            LogReadError::RemoteReadFailed,
        ] {
            let reader = RestrictedLogReader::new(
                config(),
                FakeTransport {
                    failure: Some(error),
                    ..FakeTransport::default()
                },
            )
            .unwrap();
            let rendered = reader
                .read_log("/tmp/service.log", 8)
                .unwrap_err()
                .to_string();
            assert_eq!(rendered, error.to_string());
            assert!(!rendered.contains("/tmp/service.log"));
            assert!(!rendered.contains("PRIVATE KEY"));
            assert!(!rendered.contains("PASSPHRASE"));
        }
    }

    #[test]
    fn retrieves_multiple_files_through_the_restricted_reader() {
        let mut files = HashMap::new();
        files.insert("/tmp/first.log".to_string(), b"one".to_vec());
        files.insert("/tmp/second.log".to_string(), b"two".to_vec());
        let transport = FakeTransport {
            files,
            ..FakeTransport::default()
        };
        let reader = RestrictedLogReader::new(config(), transport).unwrap();
        let first = reader.read_log("/tmp/first.log", 8).unwrap();
        let second = reader.read_log("/tmp/second.log", 8).unwrap();
        assert_eq!(first.bytes, b"one");
        assert_eq!(second.bytes, b"two");
    }
}
