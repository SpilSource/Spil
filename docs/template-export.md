# Export a profile as a template

Call `spil_templates::export` with the authored configuration, a profile ID
and a single-segment template name:

```rust
let profile = spil_model::id::ProfileId::new("desk")?;
let documents = spil_templates::export(&config, &profile, "studio")?;
let manifest = &documents["template.yaml"];
```

The result is a sorted map from relative paths to UTF-8 YAML. The caller can
preview or save the documents together at the root of a template directory.
Export performs no filesystem, network or Git operations.

The exporter flattens inheritance and applies overrides, then uses
`spil_config_files::canonical` to validate and serialize the selected profile,
its member pages and dock, and the buttons placed on them. `profiles/`, `pages/`
and `buttons/` contain one document per local ID. Existing `tpl.<name>.`
prefixes are removed from IDs, placements, profile references and navigation
targets, including variants. Colliding local IDs and IDs that would overflow
when namespaced again cause an error. Hub settings, connector definitions,
contexts, aliases and machine groups are excluded.

## Review the suggested inputs

`template.yaml` starts at version `1.0.0` with `connectors: {}`. Add connector
version requirements if known. Each suggestion has a type and the original
concrete default. The button refers to it structurally, for example
`params: {key: {input: toggle_key}}`:

```yaml
name: example
version: '1.0.0'
connectors: {}
inputs:
  toggle_key: {type: string, default: mic}
  active_state: {type: state, default: mock.mic}
```

State paths in labels and conditions share a `state` input per path. Action
parameters, including nested values and variant calls, get independent `string`,
`number` or `bool` inputs. Nulls and comparison operands stay literal.
An `asset` default is `{asset: "sha256:…"}`. The same hash reuses one input;
`icon: {input: icon_hash}` replaces the entire asset reference. Asset bytes are not
included. Use hashes in place of URL or path sources before exporting.

The exporter rejects secret references, common credential fields and existing
input references in arbitrary parameter data. Review free text, notes and
defaults for private content before publishing. To rename an input, update
its manifest key and all matching `{input: …}` references.

The [example](../templates/example/) uses `mock.toggle` with the built-in
microphone key. To toggle the camera instead, set `toggle_key` to `camera`
and `active_state` to `mock.camera`.
