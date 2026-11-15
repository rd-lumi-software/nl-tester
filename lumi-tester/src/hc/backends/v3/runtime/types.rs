use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};

/// Capabilities that the Phase 1 Home Controller boundary can require.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum V3Capability {
    Health,
    DeviceDiscovery,
    DeviceState,
    DeviceControl,
    RealtimeCellReadback,
}

impl V3Capability {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "health" => Some(Self::Health),
            "device_discovery" => Some(Self::DeviceDiscovery),
            "device_state" => Some(Self::DeviceState),
            "device_control" => Some(Self::DeviceControl),
            "realtime_cell_readback" => Some(Self::RealtimeCellReadback),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Health => "health",
            Self::DeviceDiscovery => "device_discovery",
            Self::DeviceState => "device_state",
            Self::DeviceControl => "device_control",
            Self::RealtimeCellReadback => "realtime_cell_readback",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct V3EntityParams {
    pub entity: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct V3IndexedValue {
    pub idx: u64,
    pub value: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct V3StateParams {
    pub entity: String,
    pub state: Vec<V3IndexedValue>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct V3SubscribeParams {
    pub channels: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct V3ExpectParams {
    pub entity: String,
    pub event: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct V3LogFile {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct V3GetLogParams {
    pub files: Vec<V3LogFile>,
    pub optional: bool,
}

/// Semantic operations stay separate from App driver commands.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum V3Command {
    HcHealth,
    HcGetEntities,
    HcGetState(V3EntityParams),
    HcControl(V3StateParams),
    /// Explicit control dispatch that returns the HTTP response without a state readback.
    HcDispatch(V3StateParams),
    HcWaitState(V3StateParams),
    WsSubscribe(V3SubscribeParams),
    WsExpect(V3ExpectParams),
    WsSnapshot(V3EntityParams),
    HcGetLog(V3GetLogParams),
}

impl V3Command {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::HcHealth => "hcHealth",
            Self::HcGetEntities => "hcGetEntities",
            Self::HcGetState(_) => "hcGetState",
            Self::HcControl(_) | Self::HcDispatch(_) => "hcControl",
            Self::HcWaitState(_) => "hcWaitState",
            Self::WsSubscribe(_) => "wsSubscribe",
            Self::WsExpect(_) => "wsExpect",
            Self::WsSnapshot(_) => "wsSnapshot",
            Self::HcGetLog(_) => "hcGetLog",
        }
    }

    pub fn required_capabilities(&self) -> Vec<V3Capability> {
        match self {
            Self::HcHealth => vec![V3Capability::Health],
            Self::HcGetEntities => vec![V3Capability::DeviceDiscovery],
            Self::HcGetState(_) | Self::HcWaitState(_) => {
                vec![V3Capability::DeviceState]
            }
            Self::HcControl(_) => vec![
                V3Capability::DeviceControl,
                V3Capability::DeviceState,
            ],
            Self::HcDispatch(_) => vec![V3Capability::DeviceControl],
            Self::WsSubscribe(_) | Self::WsExpect(_) | Self::WsSnapshot(_) => {
                vec![V3Capability::RealtimeCellReadback]
            }
            Self::HcGetLog(_) => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct V3CommandRequirement {
    pub index: usize,
    pub name: String,
    /// Advertised capability union. HcControl's readback entries are an
    /// any-of alternative enforced by profile preflight, not a conjunction.
    pub capabilities: Vec<V3Capability>,
}

impl V3CommandRequirement {
    pub fn for_command(index: usize, command: &V3Command) -> Self {
        Self {
            index,
            name: command.display_name().to_string(),
            capabilities: command.required_capabilities(),
        }
    }
}

/// Return an actionable message for operations that are intentionally deferred
/// by the single-device Phase 1 contract.
pub fn deferred_command_message(name: &str) -> Option<String> {
    let deferred = matches!(
        name,
        "hcConfig"
            | "hcExecute"
            | "groupControl"
            | "sceneControl"
            | "scheduleControl"
            | "ruleControl"
            | "cloudRequest"
            | "mqttPublish"
            | "sshCommand"
            | "serialCommand"
            | "bridgeScan"
            | "hardwareJig"
    );

    deferred.then(|| {
        format!(
            "V3 HC command '{name}' is deferred outside the single-device system_journey scope"
        )
    })
}

pub fn parse_v3_command(name: &str, params: &Value) -> anyhow::Result<Option<V3Command>> {
    let command = match name {
        "hcHealth" => {
            ensure_no_params(name, params)?;
            Some(V3Command::HcHealth)
        }
        "hcGetEntities" => {
            ensure_no_params(name, params)?;
            Some(V3Command::HcGetEntities)
        }
        "hcGetState" => Some(V3Command::HcGetState(parse_entity_params(name, params)?)),
        "hcControl" => {
            let state = parse_state_params(name, params)?;
            match params
                .get(Value::String("mode".into()))
                .and_then(Value::as_str)
            {
                None | Some("verified-readback") => Some(V3Command::HcControl(state)),
                Some("dispatch-only") => Some(V3Command::HcDispatch(state)),
                Some(mode) => anyhow::bail!(
                    "V3 HC command '{name}' field 'mode' has unsupported value '{mode}'; expected 'verified-readback' or 'dispatch-only'"
                ),
            }
        }
        "hcWaitState" => Some(V3Command::HcWaitState(parse_state_params(name, params)?)),
        "wsSubscribe" => Some(V3Command::WsSubscribe(parse_subscribe_params(name, params)?)),
        "wsExpect" => Some(V3Command::WsExpect(parse_expect_params(name, params)?)),
        "wsSnapshot" => Some(V3Command::WsSnapshot(parse_entity_params(name, params)?)),
        "hcGetLog" => Some(V3Command::HcGetLog(parse_get_log_params(name, params)?)),
        _ => None,
    };

    Ok(command)
}

fn parse_get_log_params(name: &str, params: &Value) -> anyhow::Result<V3GetLogParams> {
    let map = params_mapping(name, params)?;
    let values = map
        .get(Value::String("files".to_string()))
        .ok_or_else(|| anyhow::anyhow!("V3 HC command '{name}' requires 'files'"))?
        .as_sequence()
        .ok_or_else(|| anyhow::anyhow!("V3 HC command '{name}' field 'files' must be a list"))?;
    if values.is_empty() {
        anyhow::bail!("V3 HC command '{name}' requires at least one file");
    }

    let mut files = Vec::with_capacity(values.len());
    let mut names = std::collections::HashSet::new();
    for (index, value) in values.iter().enumerate() {
        let item = value.as_mapping().ok_or_else(|| {
            anyhow::anyhow!("V3 HC command '{name}' file at index {index} must be a mapping")
        })?;
        let file_name = required_string(item, "name", name)?;
        validate_log_name(&file_name).map_err(|reason| {
            anyhow::anyhow!(
                "V3 HC command '{name}' file at index {index} has invalid name: {reason}"
            )
        })?;
        if !names.insert(file_name.to_ascii_lowercase()) {
            anyhow::bail!("V3 HC command '{name}' file names must be unique");
        }
        let path = required_string(item, "path", name)?;
        validate_remote_log_path(&path).map_err(|reason| {
            anyhow::anyhow!(
                "V3 HC command '{name}' file at index {index} has invalid path: {reason}"
            )
        })?;
        files.push(V3LogFile {
            name: file_name,
            path,
        });
    }

    let optional = match map.get(Value::String("optional".to_string())) {
        Some(value) => value.as_bool().ok_or_else(|| {
            anyhow::anyhow!("V3 HC command '{name}' field 'optional' must be a boolean")
        })?,
        None => false,
    };
    Ok(V3GetLogParams { files, optional })
}

pub fn validate_log_name(name: &str) -> Result<(), &'static str> {
    if name.trim().is_empty() || name == "." || name == ".." {
        return Err("must not be empty or a dot segment");
    }
    if !name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err("may contain only ASCII letters, digits, hyphens, and underscores");
    }
    Ok(())
}

pub fn validate_remote_log_path(path: &str) -> Result<(), &'static str> {
    if !path.starts_with('/') || path.as_bytes().contains(&0) {
        return Err("must be an absolute remote path");
    }
    if path.split('/').any(|segment| segment == "..") {
        return Err("must not contain '..' path segments");
    }
    Ok(())
}

fn parse_entity_params(name: &str, params: &Value) -> anyhow::Result<V3EntityParams> {
    let map = params_mapping(name, params)?;
    Ok(V3EntityParams {
        entity: required_string(map, "entity", name)?,
    })
}

fn parse_state_params(name: &str, params: &Value) -> anyhow::Result<V3StateParams> {
    let map = params_mapping(name, params)?;
    if map.contains_key(Value::String("capability".to_string())) {
        anyhow::bail!(
            "V3 HC command '{name}' uses deferred capability alias; use explicit state with idx and value"
        );
    }

    let entity = required_string(map, "entity", name)?;
    let state = map
        .get(Value::String("state".to_string()))
        .ok_or_else(|| anyhow::anyhow!("V3 HC command '{name}' requires 'state'"))?;
    let values = state
        .as_sequence()
        .ok_or_else(|| anyhow::anyhow!("V3 HC command '{name}' field 'state' must be a list"))?;

    if values.is_empty() {
        anyhow::bail!("V3 HC command '{name}' field 'state' must not be empty");
    }

    let state = values
        .iter()
        .enumerate()
        .map(|(position, value)| parse_indexed_value(name, position, value))
        .collect::<anyhow::Result<Vec<_>>>()?;

    Ok(V3StateParams { entity, state })
}

fn parse_subscribe_params(name: &str, params: &Value) -> anyhow::Result<V3SubscribeParams> {
    let map = params_mapping(name, params)?;
    let channels = map
        .get(Value::String("channels".to_string()))
        .ok_or_else(|| anyhow::anyhow!("V3 HC command '{name}' requires 'channels'"))?
        .as_sequence()
        .ok_or_else(|| anyhow::anyhow!("V3 HC command '{name}' field 'channels' must be a list"))?
        .iter()
        .enumerate()
        .map(|(index, value)| {
            value.as_str().map(str::to_owned).ok_or_else(|| {
                anyhow::anyhow!(
                    "V3 HC command '{name}' channel at index {index} must be a string"
                )
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    if channels.is_empty() {
        anyhow::bail!("V3 HC command '{name}' requires at least one channel");
    }

    Ok(V3SubscribeParams { channels })
}

fn parse_expect_params(name: &str, params: &Value) -> anyhow::Result<V3ExpectParams> {
    let map = params_mapping(name, params)?;
    let entity = required_string(map, "entity", name)?;
    let event = map
        .get(Value::String("event".to_string()))
        .ok_or_else(|| anyhow::anyhow!("V3 HC command '{name}' requires 'event'"))?
        .clone();
    if !event.is_mapping() {
        anyhow::bail!("V3 HC command '{name}' field 'event' must be a mapping");
    }

    if let Some(state) = event.get(Value::String("state".to_string())) {
        let values = state.as_sequence().ok_or_else(|| {
            anyhow::anyhow!("V3 HC command '{name}' event field 'state' must be a list")
        })?;
        for (position, value) in values.iter().enumerate() {
            parse_indexed_value(name, position, value)?;
        }
    }

    Ok(V3ExpectParams { entity, event })
}

fn params_mapping<'a>(name: &str, params: &'a Value) -> anyhow::Result<&'a Mapping> {
    params
        .as_mapping()
        .ok_or_else(|| anyhow::anyhow!("V3 HC command '{name}' requires a mapping"))
}

fn required_string(map: &Mapping, field: &str, name: &str) -> anyhow::Result<String> {
    let value = map
        .get(Value::String(field.to_string()))
        .ok_or_else(|| anyhow::anyhow!("V3 HC command '{name}' requires '{field}'"))?;
    let value = value
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("V3 HC command '{name}' field '{field}' must be a string"))?;
    if value.trim().is_empty() {
        anyhow::bail!("V3 HC command '{name}' field '{field}' must not be empty");
    }
    if field == "entity" && value.parse::<u64>().is_err() {
        anyhow::bail!(
            "V3 HC command '{name}' field '{field}' must be a decimal u64 string"
        );
    }
    Ok(value.to_string())
}

fn ensure_no_params(name: &str, params: &Value) -> anyhow::Result<()> {
    if params.is_null() || params.as_mapping().is_some_and(Mapping::is_empty) {
        return Ok(());
    }
    anyhow::bail!("V3 HC command '{name}' must not accept parameters")
}

fn parse_indexed_value(
    name: &str,
    position: usize,
    value: &Value,
) -> anyhow::Result<V3IndexedValue> {
    let map = value.as_mapping().ok_or_else(|| {
        anyhow::anyhow!(
            "V3 HC command '{name}' state item at position {position} must be a mapping"
        )
    })?;
    let idx_value = map
        .get(Value::String("idx".to_string()))
        .ok_or_else(|| anyhow::anyhow!("V3 HC command '{name}' state item requires 'idx'"))?;
    let idx_number = idx_value.as_u64().ok_or_else(|| {
        anyhow::anyhow!(
            "V3 HC command '{name}' state item 'idx' must be an explicit non-negative integer"
        )
    })?;
    let state_value = map
        .get(Value::String("value".to_string()))
        .ok_or_else(|| anyhow::anyhow!("V3 HC command '{name}' state item requires 'value'"))?;

    Ok(V3IndexedValue {
        idx: idx_number,
        value: state_value.clone(),
    })
}
