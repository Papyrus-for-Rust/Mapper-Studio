# Mapper plugins

Mapper runs local executable plugins on demand. Open **Window → Plugins**, add a package's `mapper-plugin.json`, choose an action, and set its inputs. Plugins run with your account's file and network access. Install packages from developers you trust.

## Run the Map QA example

From the repository root, package the example on Windows.

```powershell
./tools/Build-PluginSdkExample.ps1 -Example map_qa -OutputDirectory "$env:TEMP/mapper-map-qa"
```

In Mapper, add the printed manifest path and select **Check generated map**. Choose a completed map. **Show on map** centers the viewport on a finding with a location. The action inspects the generated result, so apply any pending edits before running it again.

The example reports missing required monument placements when Mapper knows the count. It also flags roads and rails with no endpoint join within the configured radius. These findings are geometry checks against path controls. A detached path may be intentional.

On the CLI, run the same action against an exported map.

```powershell
mapper plugins check-map "$env:TEMP/mapper-map-qa/mapper-plugin.json" check-map --map world.map
```

Use `--parameters parameters.json` to pass values such as `{"join_radius_m":12}`. `mapper plugins inspect MANIFEST` shows the declared actions and controls.

## Write an action

Start with [Map QA](../src/mapper-plugin-sdk/examples/map_qa.rs) or the [recipe example](../src/mapper-plugin-sdk/examples/monument_policy.rs). Rust plugins can use [mapper-plugin-sdk](../src/mapper-plugin-sdk/) as a Cargo dependency by pinning a repository revision. Executables in other languages can implement the same JSON protocol.

| Capability | Input | Result |
| --- | --- | --- |
| `recipe.inspect` | Recipe JSON | Read-only report |
| `recipe.transform` | Recipe JSON | Validated replacement recipe, applied as one Undo step |
| `map.inspect` | Versioned map snapshot | Read-only report with optional locations |

1. Declare the capabilities and actions in a `papyrus-mapper-plugin` manifest. Set `api_version` to `1`. Give each action a stable ID and declare its parameters to get native controls and validation. The build script generates complete manifests for both examples.
2. Package the manifest beside the executable. Set `executable` to a relative path within the package and `executable_sha256` to the executable's lowercase SHA-256. On Windows use a direct `.exe` entry point.
3. Read one JSON request from stdin through EOF. Echo its `protocol` and `id` in one JSON response to stdout, then exit. Send diagnostic text to stderr. Use an `error` string for application failures.
4. Recompute the hash when shipping a new executable. Developers and users re-inspect the package when its manifest or executable changes.

### Map snapshot version 1

A map request includes `protocol`, `id`, `action`, `parameters`, and `map`. Rust code can use `map::serve_map_stdio` and the [snapshot types](../src/mapper-plugin-sdk/src/map.rs).

- `map.schema` is the snapshot version. `size` is the map width in metres.
- `seeds` uses the names `master`, `terrain`, `biomes`, `rivers`, `roads`, `monuments`, and `decoration` when available. `required_missing` is the known count of unplaced required targets.
- Monument positions are `[x, y, z]` in metres and yaw is in degrees. Names, asset paths, and numeric prefab IDs are optional.
- Paths include a name, kind, and horizontal control points `[x, z]` in metres. Kinds are `road`, `trail`, `rail`, `river`, and `other`.
- A standalone `.map` provides serialized paths and numeric monument prefab IDs. Seeds, friendly names, and required-target counts depend on the Mapper session. For incomplete desktop results without an export archive, paths come from the retained editor routes.

A report contains `summary` and at most 128 `findings`. Each finding has `severity` (`info`, `warning`, or `error`), `message`, and an optional world `position` in `[x, z]` order.

```json
{
  "protocol": 1,
  "id": 1,
  "report": {
    "summary": "Checked map paths",
    "findings": [
      {"severity": "warning", "message": "Rail 2 has no endpoint join.", "position": [150.0, -84.0]}
    ]
  },
  "error": null
}
```

Requests and responses are capped at 4 MiB. Keep report text short and treat optional fields as unavailable when omitted. Mapper cancels long-running actions and rejects replies with a mismatched request ID.
