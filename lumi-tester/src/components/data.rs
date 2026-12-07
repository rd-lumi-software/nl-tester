//! Typed external records for testcase runs. CSV cells deliberately remain strings.
use anyhow::{bail, ensure, Context, Result};
use serde_json::{Map, Value};
use std::{collections::BTreeSet, path::Path};

pub fn read_records(path: &Path) -> Result<Vec<Value>> {
    let records = match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "json" => match serde_json::from_str::<Value>(&std::fs::read_to_string(path)?)? {
            Value::Object(map) => vec![Value::Object(map)],
            Value::Array(rows) => rows,
            _ => bail!("JSON data must be an object or array of objects"),
        },
        "csv" => {
            let mut reader = csv::Reader::from_path(path)?;
            let headers = reader.headers()?.clone();
            let mut names = BTreeSet::new();
            for name in &headers {
                ensure!(
                    !name.is_empty() && names.insert(name),
                    "CSV headers must be nonempty and unique"
                );
            }
            reader
                .records()
                .map(|row| {
                    let row = row.context("invalid CSV record")?;
                    Ok(Value::Object(
                        headers
                            .iter()
                            .zip(row.iter())
                            .map(|(k, v)| (k.into(), Value::String(v.into())))
                            .collect::<Map<_, _>>(),
                    ))
                })
                .collect::<Result<Vec<_>>>()?
        }
        _ => bail!("data file must be .json or .csv"),
    };
    ensure!(!records.is_empty(), "data records must not be empty");
    for (i, record) in records.iter().enumerate() {
        ensure!(
            record.is_object(),
            "data record {} must be an object",
            i + 1
        );
    }
    Ok(records)
}
