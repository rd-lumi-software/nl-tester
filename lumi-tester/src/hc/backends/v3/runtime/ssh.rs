use super::profile::{SshConnectionSource, V3Ssh};
use super::types::validate_remote_log_path;
use serde::{Deserialize, Serialize};
use ssh2::{CheckResult, KnownHostFileKind, Session};
use std::io::{self, Read};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct SshProfile {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub private_key_file: PathBuf,
    pub passphrase_file: PathBuf,
    pub host_key_policy: HostKeyPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_hosts_file: Option<PathBuf>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum HostKeyPolicy {
    Strict,
    LabAcceptPresentedKey,
}

pub const MAX_LOG_BYTES: u64 = 64 * 1024 * 1024;

impl V3Ssh {
    /// Resolve connection references only; never opens credential files or connects.
    pub fn resolve_connection(&self) -> Result<SshProfile, LogReadError> {
        match &self.connection {
            SshConnectionSource::Direct(profile) => Ok(profile.clone()),
            SshConnectionSource::Environment(config) => {
                let port = required_env_value(&config.port_env)?
                    .parse::<u16>()
                    .map_err(|_| LogReadError::InvalidConfiguration)?;
                if port == 0 {
                    return Err(LogReadError::InvalidConfiguration);
                }
                Ok(SshProfile {
                    host: required_env_value(&config.host_env)?,
                    port,
                    user: required_env_value(&config.username_env)?,
                    private_key_file: PathBuf::from(required_env_value(
                        &config.private_key_path_env,
                    )?),
                    passphrase_file: PathBuf::from(required_env_value(
                        &config.passphrase_file_path_env,
                    )?),
                    host_key_policy: HostKeyPolicy::Strict,
                    known_hosts_file: Some(PathBuf::from(required_env_value(
                        &config.known_hosts_path_env,
                    )?)),
                })
            }
        }
    }
}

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

        let connection = config.resolve_connection()?;
        read_ssh_log(
            &connection,
            Duration::from_millis(config.timeout_ms),
            remote_path,
            max_bytes,
        )
    }
    fn text_secrets(&self, config: &V3Ssh) -> Vec<String> {
        let mut secrets = Vec::new();
        let paths = match &config.connection {
            SshConnectionSource::Direct(connection) => [
                Some(connection.private_key_file.clone()),
                Some(connection.passphrase_file.clone()),
            ],
            SshConnectionSource::Environment(connection) => [
                std::env::var_os(&connection.private_key_path_env).map(PathBuf::from),
                std::env::var_os(&connection.passphrase_file_path_env).map(PathBuf::from),
            ],
        };
        for (path, include_short_value) in [(paths[0].as_ref(), false), (paths[1].as_ref(), true)] {
            let Some(path) = path else {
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

pub(super) fn required_env_value(name: &str) -> Result<String, LogReadError> {
    let value = std::env::var(name).map_err(|_| LogReadError::MissingConfiguration)?;
    if value.trim().is_empty() {
        return Err(LogReadError::MissingConfiguration);
    }
    Ok(value)
}

pub fn host_key_policy_accepts(
    policy: &HostKeyPolicy,
    presented_key_exists: bool,
    known_hosts_matches: bool,
) -> bool {
    if !presented_key_exists {
        return false;
    }
    match policy {
        HostKeyPolicy::Strict => known_hosts_matches,
        HostKeyPolicy::LabAcceptPresentedKey => true,
    }
}

/// The shared SSH/SFTP implementation for flow and scenario log readers.
/// Authentication opens credential references only at runtime.
pub fn read_ssh_log(
    ssh: &SshProfile,
    timeout: Duration,
    remote_path: &str,
    max_bytes: u64,
) -> Result<LogFileData, LogReadError> {
    if timeout.is_zero() || timeout.as_millis() > u32::MAX as u128 {
        return Err(LogReadError::InvalidConfiguration);
    }
    validate_remote_log_path(remote_path).map_err(|_| LogReadError::InvalidPath)?;
    if max_bytes == 0 || max_bytes > MAX_LOG_BYTES {
        return Err(LogReadError::InvalidLimit);
    }
    if ssh.host.trim().is_empty() || ssh.user.trim().is_empty() || ssh.port == 0 {
        return Err(LogReadError::InvalidConfiguration);
    }

    let address = (ssh.host.as_str(), ssh.port)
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
    session.set_timeout(timeout.as_millis() as u32);
    session.set_tcp_stream(stream);
    session
        .handshake()
        .map_err(|_| LogReadError::TransportFailed)?;
    verify_profile_host_key(&session, ssh)?;

    let passphrase = std::fs::read_to_string(&ssh.passphrase_file)
        .map_err(|_| LogReadError::AuthenticationFailed)?;
    let passphrase = passphrase.trim_end_matches(['\r', '\n']);
    session
        .userauth_pubkey_file(&ssh.user, None, &ssh.private_key_file, Some(passphrase))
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

fn verify_profile_host_key(session: &Session, profile: &SshProfile) -> Result<(), LogReadError> {
    let (key, _) = session.host_key().ok_or(LogReadError::HostKeyRejected)?;
    let known_hosts_matches = match profile.host_key_policy {
        HostKeyPolicy::LabAcceptPresentedKey => false,
        HostKeyPolicy::Strict => {
            let path = profile
                .known_hosts_file
                .as_deref()
                .ok_or(LogReadError::HostKeyRejected)?;
            let mut known_hosts = session
                .known_hosts()
                .map_err(|_| LogReadError::HostKeyRejected)?;
            known_hosts
                .read_file(path, KnownHostFileKind::OpenSSH)
                .map_err(|_| LogReadError::HostKeyRejected)?;
            matches!(
                known_hosts.check_port(&profile.host, profile.port, key),
                CheckResult::Match
            )
        }
    };
    if host_key_policy_accepts(&profile.host_key_policy, true, known_hosts_matches) {
        Ok(())
    } else {
        Err(LogReadError::HostKeyRejected)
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
            connection: SshConnectionSource::Environment(
                crate::hc::backends::v3::runtime::profile::SshEnvironment {
                    host_env: "TEST_HC_SSH_HOST".into(),
                    port_env: "TEST_HC_SSH_PORT".into(),
                    username_env: "TEST_HC_SSH_USERNAME".into(),
                    private_key_path_env: "TEST_HC_SSH_PRIVATE_KEY_PATH".into(),
                    passphrase_file_path_env: "TEST_HC_SSH_PASSPHRASE_FILE_PATH".into(),
                    known_hosts_path_env: "TEST_HC_SSH_KNOWN_HOSTS_PATH".into(),
                },
            ),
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
    fn direct_profile_reaches_transport_without_env_or_credential_reads_and_without_retry() {
        struct CheckProfile(std::sync::Arc<std::sync::atomic::AtomicUsize>);
        impl SftpTransport for CheckProfile {
            fn read_bounded(
                &self,
                config: &V3Ssh,
                _: &str,
                _: u64,
            ) -> Result<LogFileData, LogReadError> {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let profile = config.resolve_connection()?;
                assert_eq!(profile.host, "127.0.0.1");
                assert_eq!(profile.port, 2222);
                assert_eq!(
                    profile.host_key_policy,
                    HostKeyPolicy::LabAcceptPresentedKey
                );
                assert!(profile.known_hosts_file.is_none());
                Err(LogReadError::AuthenticationFailed)
            }
        }
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let reader = RestrictedLogReader::new(
            V3Ssh {
                connection: SshConnectionSource::Direct(SshProfile {
                    host: "127.0.0.1".into(),
                    port: 2222,
                    user: "fake-user".into(),
                    private_key_file: "nonexistent-fake-key".into(),
                    passphrase_file: "nonexistent-fake-passphrase".into(),
                    host_key_policy: HostKeyPolicy::LabAcceptPresentedKey,
                    known_hosts_file: None,
                }),
                timeout_ms: 1000,
                max_log_bytes: 16,
            },
            CheckProfile(calls.clone()),
        )
        .unwrap();
        assert_eq!(
            reader.read_log("/tmp/service.log", 8),
            Err(LogReadError::AuthenticationFailed)
        );
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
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
