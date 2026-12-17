//! TypeScript modules assembled from the protocol catalogue and generated files.

use std::collections::BTreeSet;

use spil_protocol::methods::{MethodKind, MethodTs};

use crate::tree::Tree;

pub(crate) fn methods_ts(methods: &[MethodTs], available: &BTreeSet<String>) -> String {
    let mut imports = BTreeSet::new();
    let mut requests = String::new();
    let mut notifications = String::new();
    for method in methods {
        for ty in std::iter::once(&method.params_ts).chain(&method.result_ts) {
            let identifiers = ty.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$');
            imports.extend(identifiers.filter(|name| available.contains(*name)));
        }

        let entries = match method.kind {
            MethodKind::Request => &mut requests,
            MethodKind::Notification => &mut notifications,
        };
        entries.push_str(&format!(
            "  \"{}\": {{ params: {}",
            method.name, method.params_ts
        ));
        if let Some(result) = &method.result_ts {
            entries.push_str("; result: ");
            entries.push_str(result);
        }
        entries.push_str(" };\n");
    }

    let mut header = String::new();
    for name in imports {
        header.push_str(&format!("import type {{ {name} }} from \"./{name}\";\n"));
    }
    if !header.is_empty() {
        header.push('\n');
    }
    format!(
        "{header}export type RequestMethods = {{\n{requests}}};\n\n\
         export type NotificationMethods = {{\n{notifications}}};\n"
    )
}

pub(crate) fn barrel(tree: &Tree) -> String {
    tree.keys()
        .filter_map(|path| path.strip_suffix(".ts"))
        .filter(|module| *module != "index")
        .map(|module| format!("export type * from \"./{module}\";\n"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn methods_split_requests_and_notifications_and_import_referenced_types_once() {
        let methods = [
            MethodTs {
                name: "state.delta",
                kind: MethodKind::Notification,
                params_ts: "StateDelta".into(),
                result_ts: None,
            },
            MethodTs {
                name: "state.snapshot",
                kind: MethodKind::Request,
                params_ts: "Array<StreamId> | null".into(),
                result_ts: Some("[Snapshot, StreamId, number]".into()),
            },
        ];
        let available = ["Stream", "StreamId", "Snapshot", "StateDelta", "Unused"]
            .map(String::from)
            .into();
        assert_eq!(
            methods_ts(&methods, &available),
            r#"import type { Snapshot } from "./Snapshot";
import type { StateDelta } from "./StateDelta";
import type { StreamId } from "./StreamId";

export type RequestMethods = {
  "state.snapshot": { params: Array<StreamId> | null; result: [Snapshot, StreamId, number] };
};

export type NotificationMethods = {
  "state.delta": { params: StateDelta };
};
"#
        );
    }

    #[test]
    fn empty_catalogue_still_exports_both_maps() {
        assert_eq!(
            methods_ts(&[], &BTreeSet::new()),
            "export type RequestMethods = {\n};\n\nexport type NotificationMethods = {\n};\n"
        );
    }

    #[test]
    fn barrel_exports_nested_types_and_methods_but_skips_itself_and_non_ts_files() {
        let tree = [
            "serde_json/JsonValue.ts",
            "index.ts",
            "methods.ts",
            "README.md",
            "Hello.ts",
            "nested/index.ts",
        ]
        .map(|path| (path.to_owned(), Vec::new()))
        .into();
        assert_eq!(
            barrel(&tree),
            r#"export type * from "./Hello";
export type * from "./methods";
export type * from "./nested/index";
export type * from "./serde_json/JsonValue";
"#
        );
    }
}
