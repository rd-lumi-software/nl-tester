use anyhow::{Context, Result};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaKind {
    Template,
    Scenario,
    Profile,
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
}
