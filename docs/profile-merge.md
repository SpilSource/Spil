# Profile inheritance and overrides

Every profile declares a `home`, even when it extends another profile.
For example, if `desk` has home `main`, page `tools` and dock `bar`, this
profile starts on `game` and keeps `main`, `tools` and `bar`:

```yaml
id: gaming
extends: [desk]
home: game
unavailable: hide
overrides:
  pages:
    game:
      title: In game
      grid: { cols: 2, rows: 1 }
      placements:
        - { button: mute, at: { col: 0, row: 0 } }
        - { button: open-tools, at: { col: 1, row: 0 } }
  buttons:
    mute:
      label: ["Mic: ", { state: pc.mic }]
      icon: { glyph: mic-off }
      notes: null
      active_when: { state: pc.muted, eq: true }
    open-tools:
      actions: [{ navigate: tools }]
    airhorn: { remove: true }
```

Define `game`, `mute`, `open-tools` and `airhorn` in the shared catalog first.
The `mute` changes apply to every occurrence in this profile, including the
dock. Other profiles still see the original definitions.

## Order and membership

1. Process `extends` depth first, left to right, then the profile itself.
   Apply each profile once. For example, if `left` and `right` both extend
   `base`, `[left, right]` applies `base`, `left`, `right`, then the child.
   Only explicitly supplied edits replace earlier fields.
2. Each layer adds `pages` in order, prepending `home` if absent. Keep the
   first occurrence of each ID. The selected profile supplies the start page, title, notes
   and `unavailable` style. The last specified `dock` wins; omission inherits.
   A dock is displayed alongside each page. To navigate to it, also list it
   as a page or home.
3. A page override must target a member or the current dock. A button override
   must target an existing button. Neither an override nor a `navigate` action
   grants membership. An empty `pages` list adds no extra pages.

## Field and removal rules

| Target | Nullable fields | Other replacement fields |
| --- | --- | --- |
| Page | `notes`, `title`, `grid` | `placements` |
| Button | `notes`, `label`, `icon`, `active_when`, `available_when` | `actions`, `variants`, `press_policy` |

Omit a field to inherit it. Use `null` to clear a nullable field. Lists,
conditions, labels, icons and grids replace the whole value. Use `[]` to
clear a list, or `press_policy: ignore` to restore the default. The map key
is the ID; nested `id` fields and unknown fields are rejected.

`remove: true` must stand alone. Removing a page drops it from membership.
The layer's home and active dock are protected. Removing a button drops its
inherited placements before the layer's replacement placements are applied.
Removed IDs cannot be edited or reintroduced by later layers. To hide a
button on just one page, replace that page's `placements` instead.

## Runtime contract

`flatten(&config, &profile_id)` returns a `Result<Config, MergeError>`. It
rejects cycles, missing references and conflicting removals. For the effective
pages and dock it checks placement references, unique cells and grid bounds.
Every placed button's normal **and** variant navigation must target a surviving
member, even if a condition would currently disable the action.

The returned view contains the member pages, current dock and placed buttons.
The selected profile has its effective `pages` and `dock`, with `extends` and
`overrides` cleared. Other profile records are still authored records. Build
each new view from the original config; the view is for rendering and dispatch,
not persistence or whole-config validation.

For asset planning, `ProfileOverlay::icons()` and `invocations()` yield
`(&ButtonId, &Icon)` and `(&ButtonId, &Invoke)` in ID order, including variant
calls after ordinary calls. `icons_mut()` and `invocations_mut()` provide
mutable values for resolution. These visit only explicitly authored values;
scan each profile once alongside the catalog.
