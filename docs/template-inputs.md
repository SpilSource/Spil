# Template inputs

Declare inputs in `template.yaml`. Each input needs a value at install time
unless it has a `default`. Explicit values replace defaults, including `false`,
zero and the empty string. Unknown inputs and `null` values are errors.

```yaml
name: studio
version: 1.0.0
connectors:
  obs: "^0.1"
inputs:
  title: {type: string, default: Studio}
  main_scene: {type: enum, values: [Intro, Main], default: Main}
  muted: {type: bool, default: false}
  delay: {type: number, min: 0, max: 5000, default: 300}
  streaming: {type: state, default: obs.streaming}
  lamp: {type: entity, domain: light}
  icon: {type: asset}
```

Use one lowercase model ID segment for each name (`[a-z0-9][a-z0-9_-]*`,
up to 128 characters). Template and installed connector versions are full
semantic versions. Quote connector requirements; they use [Cargo version
requirements](https://docs.rs/semver/latest/semver/struct.VersionReq.html)
(`1.2` means `^1.2`, `=1.2.3` pins a release). Every listed connector must
be present and compatible.

Use an object with exactly one key, `input`, wherever a whole value belongs:

```yaml
label: {input: title}
icon: {input: icon}
active_when: {state: {input: streaming}, eq: true}
actions:
  - delay_ms: {input: delay}
  - connector: obs
    action: obs.scene.switch
    params: {scene: {input: main_scene}}
```

For example, with `lamp: light.desk` and `title: Go`, the label becomes
`Go`, the delay stays an integer, and the selected icon becomes `{asset: "sha256:…"}`.
Strings like `"Go to {input: main_scene}"` and object keys are literal.
An `input` field alongside other keys is an ordinary field. Inserted values
are never interpreted as more placeholders.

| Type | Accepted value |
|---|---|
| `string` | Text up to 4096 UTF-8 bytes. |
| `number` | JSON number; optional `min` and `max` are inclusive. |
| `bool` | `true` or `false`, unquoted. |
| `enum` | One of 1–256 distinct, nonblank strings in `values`, matched exactly. |
| `state` | Fully qualified state path, e.g. `ha.sensor.co2`. |
| `entity` | Home Assistant `domain.object_id`, e.g. `light.desk`; optional `domain` restricts the choice. |
| `asset` | A Spil content hash in short or object form. Upload or resolve it on the hub first. |

Inputs are configuration data. Use only non-sensitive values; secret inputs
and `{secret: …}` input values are unsupported. An input cannot supply the
name in a secret reference. Defaults are checked even
when overridden. State, entity and asset checks validate syntax, not availability.

The manifest accepts up to 256 connectors and 256 inputs. Versions and
requirements are capped at 256 bytes. Enum choices and state keys have the
same byte limit as strings. Each document may be nested at most 64 levels;
substitution allows 1 MiB of inserted data (one byte per node plus string
and key bytes), counting repeated uses separately.

## Calling the model

`TemplateManifest::validate()` checks declarations before presenting an input
form. Call `resolve` with user values and the installed connector versions,
then `substitute` once per document before decoding it as a Spil config type.
If any reference in a document fails, the document is left intact.

```rust
use std::collections::BTreeMap;
use serde_json::json;
use spil_model::template::{TemplateManifest, substitute};

let manifest: TemplateManifest = serde_saphyr::from_str(manifest_yaml)?;
let inputs = BTreeMap::from([("lamp".into(), json!("light.desk"))]);
let versions = BTreeMap::from([("obs".into(), "1.5.0".into())]);
let values = manifest.resolve(&inputs, &versions)?;
let mut step = json!({"delay_ms": {"input": "delay"}});
substitute(&mut step, &values)?;
assert_eq!(step, json!({"delay_ms": 300}));
```
