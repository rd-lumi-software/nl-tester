use anyhow::{Context, Result};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaKind {
    Template,
    Scenario,
    Profile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaVersion {
    V1Alpha1,
    V2Alpha1,
}

impl SchemaVersion {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "v1alpha1" => Ok(Self::V1Alpha1),
            "v2alpha1" => Ok(Self::V2Alpha1),
            _ => anyhow::bail!("unknown schema version '{value}'; expected v1alpha1 or v2alpha1"),
        }
    }
}

impl SchemaKind {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "template" => Ok(Self::Template),
            "scenario" => Ok(Self::Scenario),
            "profile" => Ok(Self::Profile),
            _ => anyhow::bail!(
                "unknown schema kind '{value}'; expected template, scenario, or profile"
            ),
        }
    }
    pub fn json(self) -> Result<Value> {
        let source = match self {
            Self::Template => include_str!("../../schema/business-template.schema.json"),
            Self::Scenario => include_str!("../../schema/scenario-config.schema.json"),
            Self::Profile => include_str!("../../schema/environment-profile.schema.json"),
        };
        serde_json::from_str(source).context("bundled scenario JSON Schema is invalid")
    }

    pub fn json_for_version(self, version: SchemaVersion) -> Result<Value> {
        let source = match (self, version) {
            (Self::Template, SchemaVersion::V1Alpha1) => {
                include_str!("../../schema/business-template.schema.json")
            }
            (Self::Scenario, SchemaVersion::V1Alpha1) => {
                include_str!("../../schema/scenario-config.schema.json")
            }
            (Self::Profile, SchemaVersion::V1Alpha1) => {
                include_str!("../../schema/environment-profile.schema.json")
            }
            (Self::Template, SchemaVersion::V2Alpha1) => {
                include_str!("../../schema/business-template-v2alpha1.schema.json")
            }
            (Self::Scenario, SchemaVersion::V2Alpha1) => {
                include_str!("../../schema/scenario-config-v2alpha1.schema.json")
            }
            (Self::Profile, SchemaVersion::V2Alpha1) => {
                include_str!("../../schema/environment-profile-v2alpha1.schema.json")
            }
        };
        serde_json::from_str(source).context("bundled scenario JSON Schema is invalid")
    }
}
