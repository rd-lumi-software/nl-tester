use crate::driver::traits::PlatformDriver;
use crate::parser::{types::TestCommand, yaml::parse_command_value};
use crate::runner::executor::TestExecutor;
use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[async_trait]
pub trait Ui: Send {
    async fn execute(
        &mut self,
        component: &str,
        profile: &Value,
        header: &Value,
        base: &Path,
        command: &Value,
    ) -> Result<()>;
    async fn finish(&mut self) -> Vec<String> {
        vec![]
    }
}

pub struct LegacyUi {
    output: PathBuf,
    executors: BTreeMap<String, (Value, TestExecutor)>,
}

impl LegacyUi {
    pub fn new(output: &Path) -> Self {
        Self {
            output: output.into(),
            executors: BTreeMap::new(),
        }
    }
}

/// Merge explicit flow metadata with its component's selected UI profile.
/// Conflicts are errors so a reusable flow cannot silently retarget a device.
pub(crate) fn validate_binding(profile: &Value, header: &Value) -> Result<Value> {
    let ui = profile
        .get("ui")
        .and_then(Value::as_object)
        .context("UI command requires a component profile.ui binding")?;
    let mut binding = ui.clone();
    let header = header
        .as_object()
        .context("UI flow header must be an object")?;
    for (key, value) in header {
        if let Some(bound) = ui.get(key) {
            if bound != value {
                bail!(
                    "UI header '{}' conflicts with the component profile.ui binding",
                    key
                );
            }
        }
        binding.insert(key.clone(), value.clone());
    }
    let platform = binding
        .get("platform")
        .and_then(Value::as_str)
        .context("UI binding requires an explicit platform")?;
    if !matches!(
        platform,
        "android" | "android_auto" | "ios" | "web" | "macos" | "windows"
    ) {
        bail!("Unsupported UI platform '{}'", platform);
    }
    Ok(Value::Object(binding))
}

fn validate_soft_assertions(command: &Value) -> Result<()> {
    if command.as_object().is_some_and(|fields| {
        fields
            .values()
            .any(|params| params.get("soft").and_then(Value::as_bool) == Some(true))
    }) {
        bail!("soft assertions are unsupported in component prototype; flow-wide assertion collection requires the legacy runner");
    }
    Ok(())
}

#[async_trait]
impl Ui for LegacyUi {
    async fn execute(
        &mut self,
        component: &str,
        profile: &Value,
        header: &Value,
        base: &Path,
        command: &Value,
    ) -> Result<()> {
        validate_soft_assertions(command)?;
        let binding = validate_binding(profile, header)?;
        let yaml = serde_yaml::to_value(command)?;
        let command = parse_command_value(&yaml)?.context("Expected a UI leaf command")?;
        if matches!(
            command,
            TestCommand::RunFlow(_)
                | TestCommand::Repeat(_)
                | TestCommand::Retry(_)
                | TestCommand::When(_)
                | TestCommand::ForEach(_)
                | TestCommand::Match(_)
                | TestCommand::Conditional(_)
                | TestCommand::SetVar(_)
                | TestCommand::AssertVar(_)
                | TestCommand::HttpRequest(_)
                | TestCommand::ProtocolTool { .. }
        ) {
            bail!("Control flow and protocol commands must be executed by the component runner");
        }
        let flow: crate::parser::types::TestFlow = serde_json::from_value(binding.clone())?;
        let driver_options = driver_options(&binding);
        if let Some((prior, _)) = self.executors.get(component) {
            if prior != &driver_options {
                bail!(
                    "Component '{}' cannot change UI driver binding during a run",
                    component
                );
            }
        } else {
            let driver = create_driver(&binding).await?;
            // Numbered directories avoid treating component names as filesystem paths.
            let output = self
                .output
                .join("ui")
                .join(format!("component-{}", self.executors.len() + 1));
            let executor =
                TestExecutor::new(driver, Some(&output), false, false, false, false, None);
            self.executors
                .insert(component.to_owned(), (driver_options, executor));
        }
        let executor = &mut self.executors.get_mut(component).unwrap().1;
        executor.configure_component_flow(&flow, base).await?;
        executor.execute_command(&command).await
    }

    async fn finish(&mut self) -> Vec<String> {
        let mut errors = Vec::new();
        for (component, (_, mut executor)) in std::mem::take(&mut self.executors) {
            if let Err(error) = executor.finish().await {
                errors.push(format!("UI cleanup for '{}': {:#}", component, error));
            }
            // Existing drivers release owned browser/DHU resources on Drop.
            // A browser explicitly configured with closeWhenFinish:false stays open.
            drop(executor);
        }
        errors
    }
}

fn driver_options(binding: &Value) -> Value {
    let mut options = serde_json::Map::new();
    for key in [
        "platform",
        "device",
        "browser",
        "headless",
        "cdpEndpoint",
        "closeWhenFinish",
        "speed",
    ] {
        if let Some(value) = binding.get(key) {
            options.insert(key.into(), value.clone());
        }
    }
    Value::Object(options)
}

async fn create_driver(binding: &Value) -> Result<Box<dyn PlatformDriver>> {
    let device = binding.get("device").and_then(Value::as_str);
    Ok(match binding["platform"].as_str().unwrap_or_default() {
        "android" => Box::new(
            crate::driver::android::AndroidDriver::new_with_speed(
                device,
                binding.get("speed").and_then(Value::as_str),
            )
            .await?,
        ),
        "android_auto" => {
            Box::new(crate::driver::android_auto::AndroidAutoDriver::new(device, true).await?)
        }
        "ios" => Box::new(crate::driver::ios::IosDriver::new(device).await?),
        "macos" => Box::new(crate::driver::macos::MacosDriver::new()),
        "windows" => Box::new(crate::driver::windows::WindowsDriver::new()),
        "web" => {
            use crate::driver::web::{BrowserType, WebDriver, WebDriverConfig};
            let mut config = WebDriverConfig::default();
            config.browser_type = match binding
                .get("browser")
                .and_then(Value::as_str)
                .unwrap_or("chrome")
                .to_ascii_lowercase()
                .as_str()
            {
                "firefox" => BrowserType::Firefox,
                "webkit" => BrowserType::Webkit,
                "chrome" | "chromium" => BrowserType::Chromium,
                browser => bail!("Unsupported UI browser '{}'", browser),
            };
            if let Some(headless) = binding.get("headless").and_then(Value::as_bool) {
                config.headless = headless;
            }
            if let Some(close) = binding.get("closeWhenFinish").and_then(Value::as_bool) {
                config.close_when_finish = close;
            }
            if let Some(endpoint) = binding.get("cdpEndpoint").and_then(Value::as_str) {
                config.cdp_endpoint = Some(endpoint.into());
            }
            config.base_url = binding
                .get("url")
                .and_then(Value::as_str)
                .map(str::to_owned);
            Box::new(WebDriver::new(config).await?)
        }
        platform => bail!("Unsupported UI platform '{}'", platform),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn soft_assertions_require_flow_wide_collection() {
        assert!(
            validate_soft_assertions(&json!({"assertVisible":{"text":"Missing","soft":true}}))
                .is_err()
        );
        assert!(
            validate_soft_assertions(&json!({"assertTrue":{"condition":"false","soft":true}}))
                .is_err()
        );
        assert!(validate_soft_assertions(
            &json!({"assertVisible":{"text":"Present","soft":false}})
        )
        .is_ok());
    }

    #[test]
    fn conflicting_header_cannot_override_profile() {
        let profile = json!({"ui":{"platform":"web","url":"https://one.test"}});
        assert!(validate_binding(&profile, &json!({"url":"https://two.test"})).is_err());
        assert!(validate_binding(&profile, &json!({"platform":"android"})).is_err());
    }

    #[test]
    fn missing_ui_never_defaults_to_android() {
        assert!(validate_binding(&json!({}), &json!({"platform":"android"})).is_err());
    }

    #[test]
    fn explicit_header_values_fill_unbound_fields() {
        let binding = validate_binding(
            &json!({"ui":{"platform":"web"}}),
            &json!({"url":"https://one.test"}),
        )
        .unwrap();
        assert_eq!(binding["url"], "https://one.test");
    }

    #[test]
    fn unsupported_or_missing_platform_fails_offline() {
        assert!(validate_binding(&json!({"ui":{}}), &json!({})).is_err());
        assert!(validate_binding(&json!({"ui":{"platform":"other"}}), &json!({})).is_err());
    }

    #[tokio::test]
    async fn invalid_commands_fail_before_driver_creation() {
        let output = std::env::temp_dir().join(format!("lumi-ui-{}", uuid::Uuid::new_v4()));
        let mut ui = LegacyUi::new(&output);
        let profile = json!({"ui":{"platform":"web"}});
        let soft_error = ui
            .execute(
                "app",
                &profile,
                &json!({}),
                Path::new("."),
                &json!({"assertVisible":{"text":"Missing","soft":true}}),
            )
            .await
            .unwrap_err();
        assert!(soft_error
            .to_string()
            .contains("soft assertions are unsupported"));
        assert!(ui
            .execute(
                "app",
                &profile,
                &json!({}),
                Path::new("."),
                &json!({"httpRequest":{"url":"https://one.test"}})
            )
            .await
            .is_err());
        assert!(ui
            .execute(
                "app",
                &profile,
                &json!({}),
                Path::new("."),
                &json!({"noSuchCommand":"x"})
            )
            .await
            .is_err());
        assert!(!output.exists());
    }

    #[tokio::test]
    async fn absent_binding_fails_without_creating_output() {
        let output = std::env::temp_dir().join(format!("lumi-ui-{}", uuid::Uuid::new_v4()));
        let mut ui = LegacyUi::new(&output);
        assert!(!output.exists());
        assert!(ui
            .execute(
                "app",
                &json!({}),
                &json!({}),
                Path::new("."),
                &json!({"tap":"Login"})
            )
            .await
            .is_err());
        assert!(!output.exists());
        assert!(ui.finish().await.is_empty());
    }
}
