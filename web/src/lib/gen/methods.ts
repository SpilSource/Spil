import type { ActionAck } from "./ActionAck";
import type { ActionInvoke } from "./ActionInvoke";
import type { ActionLifecycle } from "./ActionLifecycle";
import type { CatalogPage } from "./CatalogPage";
import type { CatalogQuery } from "./CatalogQuery";
import type { ConnectorEvent } from "./ConnectorEvent";
import type { Hello } from "./Hello";
import type { InputEvent } from "./InputEvent";
import type { LayoutInfo } from "./LayoutInfo";
import type { LayoutSelect } from "./LayoutSelect";
import type { RenderDiff } from "./RenderDiff";
import type { SnapshotRequest } from "./SnapshotRequest";
import type { StateDelta } from "./StateDelta";
import type { StateSnapshot } from "./StateSnapshot";
import type { SurfaceDecl } from "./SurfaceDecl";
import type { Welcome } from "./Welcome";

export type RequestMethods = {
  "session.hello": { params: Hello; result: Welcome };
  "state.snapshot": { params: SnapshotRequest; result: StateSnapshot };
  "action.invoke": { params: ActionInvoke; result: ActionAck };
  "catalog.search": { params: CatalogQuery; result: CatalogPage };
};

export type NotificationMethods = {
  "state.delta": { params: StateDelta };
  "action.lifecycle": { params: ActionLifecycle };
  "input.event": { params: InputEvent };
  "render.diff": { params: RenderDiff };
  "event.emit": { params: ConnectorEvent };
  "surface.update": { params: SurfaceDecl };
  "layout.changed": { params: LayoutInfo };
  "layout.select": { params: LayoutSelect };
};
