use mapper_plugin_sdk::{
    Severity,
    map::{MapFinding, MapPath, MapReport, MapRequest, PathKind, serve_map_stdio},
};

const MAX_ROUTE_TESTS: usize = 2_000_000;
const MAX_FINDINGS: usize = 128;

fn near_segment([x, z]: [f32; 2], [a, b]: [[f32; 2]; 2], radius: f32) -> bool {
    let dx = b[0] - a[0];
    let dz = b[1] - a[1];
    let squared = dx * dx + dz * dz;
    let fraction = if squared > 0. {
        (((x - a[0]) * dx + (z - a[1]) * dz) / squared).clamp(0., 1.)
    } else {
        0.
    };
    (x - (a[0] + dx * fraction)).powi(2) + (z - (a[1] + dz * fraction)).powi(2) <= radius * radius
}

fn family(kind: PathKind) -> Option<PathKind> {
    match kind {
        PathKind::Road | PathKind::Trail => Some(PathKind::Road),
        PathKind::Rail => Some(PathKind::Rail),
        _ => None,
    }
}

fn endpoints(path: &MapPath) -> Option<[[f32; 2]; 2]> {
    Some([*path.controls.first()?, *path.controls.last()?])
}

fn endpoint_join(
    ends: [[f32; 2]; 2],
    controls: &[[f32; 2]],
    radius: f32,
    budget: &mut usize,
) -> Option<bool> {
    for pair in controls.windows(2) {
        *budget = budget.checked_sub(1)?;
        if ends
            .iter()
            .any(|&end| near_segment(end, [pair[0], pair[1]], radius))
        {
            return Some(true);
        }
    }
    Some(false)
}

fn connects<'a>(
    path: &MapPath,
    ends: [[f32; 2]; 2],
    others: impl Iterator<Item = &'a MapPath>,
    radius: f32,
    budget: &mut usize,
) -> Option<bool> {
    for other in others {
        if endpoint_join(ends, &other.controls, radius, budget)? {
            return Some(true);
        }
        if let Some(other_ends) = endpoints(other)
            && endpoint_join(other_ends, &path.controls, radius, budget)?
        {
            return Some(true);
        }
    }
    Some(false)
}

fn check(request: MapRequest) -> Result<MapReport, String> {
    if request.action != "check-map" {
        return Err("Unknown map QA action".into());
    }
    let radius = request.parameters["join_radius_m"]
        .as_f64()
        .filter(|radius| (1. ..=100.).contains(radius))
        .ok_or("Choose a join radius from 1 to 100 metres")? as f32;
    let map = request.map;
    let mut findings = Vec::new();
    if let Some(missing) = map.required_missing.filter(|&count| count > 0) {
        findings.push(MapFinding {
            severity: Severity::Error,
            message: format!("{missing} required monument placements are missing."),
            position: None,
        });
    }
    let mut budget = MAX_ROUTE_TESTS;
    let mut limited = false;
    for (index, path) in map.paths.iter().enumerate() {
        if findings.len() >= MAX_FINDINGS - 1 {
            limited = true;
            break;
        }
        let Some(kind) = family(path.kind) else {
            continue;
        };
        let first = path.controls.first().copied();
        let last = path.controls.last().copied();
        if path.controls.len() < 2 || path.controls.windows(2).all(|pair| pair[0] == pair[1]) {
            findings.push(MapFinding {
                severity: Severity::Warning,
                message: format!("{} has no usable path length.", path.name),
                position: first,
            });
            continue;
        }
        if first == last {
            continue;
        }
        let mut others = map
            .paths
            .iter()
            .enumerate()
            .filter(|(other, item)| *other != index && family(item.kind) == Some(kind))
            .map(|(_, path)| path)
            .peekable();
        if others.peek().is_none() {
            continue;
        }
        match connects(
            path,
            [first.unwrap(), last.unwrap()],
            others,
            radius,
            &mut budget,
        ) {
            Some(true) => {}
            Some(false) => findings.push(MapFinding {
                severity: Severity::Warning,
                message: format!("{} has no endpoint join within {radius} m.", path.name),
                position: first,
            }),
            None => {
                limited = true;
                break;
            }
        }
    }
    if limited {
        findings.push(MapFinding {
            severity: Severity::Info,
            message: "Stopped checking paths at the report or work limit.".into(),
            position: None,
        });
    }
    Ok(MapReport {
        summary: format!(
            "{} m map with {} monuments and {} paths",
            map.size,
            map.monuments.len(),
            map.paths.len()
        ),
        findings,
    })
}

fn main() -> std::io::Result<()> {
    serve_map_stdio(check)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mapper_plugin_sdk::{
        json,
        map::{MapSnapshot, SNAPSHOT_VERSION},
    };

    #[test]
    fn reports_detached_route_but_accepts_a_path_joining_a_segment_midway() {
        let road = |name: &str, controls| MapPath {
            name: name.into(),
            kind: PathKind::Road,
            controls,
        };
        let report = check(MapRequest {
            protocol: 1,
            id: 7,
            action: "check-map".into(),
            parameters: json!({"join_radius_m": 8}),
            map: MapSnapshot {
                schema: SNAPSHOT_VERSION,
                size: 4000,
                seeds: Default::default(),
                required_missing: Some(1),
                monuments: Vec::new(),
                paths: vec![
                    road("main", vec![[0., 0.], [100., 0.]]),
                    road("branch", vec![[50., 2.], [50., 30.]]),
                    road("isolated", vec![[200., 0.], [300., 0.]]),
                ],
            },
        })
        .unwrap();
        assert!(
            report
                .findings
                .iter()
                .any(|item| item.position == Some([200., 0.]))
        );
        assert!(
            !report
                .findings
                .iter()
                .any(|item| item.message.starts_with("branch"))
        );
        assert!(
            report
                .findings
                .iter()
                .any(|item| item.severity == Severity::Error)
        );
    }
}
