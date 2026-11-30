//! Read-only generated-map inspection protocol.
use crate::{Severity, serve_response};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};

pub const SNAPSHOT_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapRequest {
    pub protocol: u32,
    pub id: u64,
    pub action: String,
    pub parameters: serde_json::Value,
    pub map: MapSnapshot,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapSnapshot {
    pub schema: u32,
    pub size: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seeds: BTreeMap<String, u32>,
    /// Available when Mapper has the completed generation result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_missing: Option<usize>,
    pub monuments: Vec<MapMonument>,
    pub paths: Vec<MapPath>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapMonument {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefab_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefab_id: Option<u32>,
    pub position: [f32; 3],
    pub yaw: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathKind {
    Road,
    Trail,
    Rail,
    River,
    Other,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MapPath {
    pub name: String,
    pub kind: PathKind,
    /// Horizontal world coordinates in metres, stored as [x, z].
    pub controls: Vec<[f32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapReport {
    pub summary: String,
    pub findings: Vec<MapFinding>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapFinding {
    pub severity: Severity,
    pub message: String,
    /// Optional world location [x, z] in metres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 2]>,
}

impl MapReport {
    pub fn validate(&self) -> Result<(), String> {
        crate::validate_report_text(
            &self.summary,
            self.findings.iter().map(|item| item.message.as_str()),
        )?;
        if self
            .findings
            .iter()
            .filter_map(|item| item.position)
            .flatten()
            .any(|coord| !coord.is_finite() || coord.abs() > 100_000.)
        {
            return Err("Plugin finding location is invalid".into());
        }
        Ok(())
    }
}

/// Read one map inspection request and write one report. Existing recipe actions
/// retain their original request and report schemas.
pub fn serve_map(
    input: impl io::Read,
    output: impl io::Write,
    handler: impl FnOnce(MapRequest) -> Result<MapReport, String>,
) -> io::Result<()> {
    serve_response(input, output, Some("report"), |raw| {
        let request: MapRequest = serde_json::from_slice(raw)?;
        if request.protocol != crate::API_VERSION || request.map.schema != SNAPSHOT_VERSION {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Unsupported Mapper map snapshot",
            ));
        }
        Ok((
            request.id,
            handler(request).and_then(|report| {
                report.validate()?;
                Ok((
                    "report",
                    serde_json::to_value(report).map_err(|error| error.to_string())?,
                ))
            }),
        ))
    })
}

pub fn serve_map_stdio(
    handler: impl FnOnce(MapRequest) -> Result<MapReport, String>,
) -> io::Result<()> {
    serve_map(io::stdin().lock(), io::stdout().lock(), handler)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    #[test]
    fn map_inspection_preserves_request_id_and_finding_location() {
        let mut input = json!({
            "protocol": 1, "id": 17, "action": "check-map", "parameters": {},
            "map": {"schema": 1, "size": 4000, "monuments": [], "paths": []}
        });
        let mut output = Vec::new();
        serve_map(input.to_string().as_bytes(), &mut output, |request| {
            assert_eq!(request.map.size, 4000);
            assert!(request.map.seeds.is_empty());
            Ok(MapReport {
                summary: "One finding".into(),
                findings: vec![MapFinding {
                    severity: Severity::Warning,
                    message: "Check this path".into(),
                    position: Some([10., -12.]),
                }],
            })
        })
        .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(value["id"], 17);
        assert_eq!(
            value["report"]["findings"][0]["position"],
            json!([10.0, -12.0])
        );
        input["map"]["schema"] = json!(2);
        assert!(serve_map(input.to_string().as_bytes(), io::sink(), |_| unreachable!()).is_err());
    }
}
