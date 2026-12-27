import type {
  Activity,
  ControlRender,
  LayoutInfo,
  RenderDiff,
  Scope,
  StateDelta,
  StateSnapshot,
  StateValue,
  StreamId,
  Tone,
} from '$lib/gen';

export function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function validWelcome(value: unknown): boolean {
  return (
    isObject(value) &&
    value.negotiated_version === 1 &&
    typeof value.node_id === 'string' &&
    typeof value.hub_id === 'string' &&
    typeof value.hub_version === 'string' &&
    Array.isArray(value.scopes) &&
    value.scopes.includes('surface:press' satisfies Scope) &&
    value.scopes.every((scope) => typeof scope === 'string')
  );
}

function isSequence(value: unknown): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
}

function validEntries(entries: unknown): boolean {
  return (
    isObject(entries) &&
    Object.values(entries).every(
      (entry) =>
        isObject(entry) &&
        (entry.status === 'unknown' || (entry.status === 'known' && 'value' in entry)),
    )
  );
}

export function knownString(entry: StateValue | undefined): string | undefined {
  return entry?.status === 'known' && typeof entry.value === 'string' ? entry.value : undefined;
}

export function isSnapshot(value: unknown, stream: StreamId): value is StateSnapshot {
  return (
    isObject(value) &&
    value.stream === stream &&
    isSequence(value.seq) &&
    (stream === 'layout'
      ? isObject(value.entries) && Object.keys(value.entries).length === 0
      : validEntries(value.entries))
  );
}

// Page and dock each fit one 16×16 grid; their controls are packed consecutively.
const gridLimit = 16;
export const layoutGrid = { cols: gridLimit, rows: 2 * gridLimit };

function isLayoutId(value: unknown): value is string {
  return (
    typeof value === 'string' &&
    value.length <= 128 &&
    /^[a-z0-9][a-z0-9_-]*(\.[a-z0-9][a-z0-9_-]*)*$/.test(value)
  );
}

function isDimension(value: unknown): value is number {
  return isSequence(value) && value <= gridLimit;
}

export function readLayout(value: unknown): LayoutInfo | undefined {
  if (!isObject(value)) return;
  const {
    profile,
    profiles,
    page,
    title,
    pending,
    pinned,
    auto,
    defer,
    cols,
    rows,
    dock_cols,
    dock_rows,
    can_back,
  } = value;
  if (
    !Array.isArray(profiles) ||
    !profiles.every(isLayoutId) ||
    new Set(profiles).size !== profiles.length ||
    typeof title !== 'string' ||
    typeof pinned !== 'boolean' ||
    typeof auto !== 'boolean' ||
    typeof defer !== 'boolean' ||
    typeof can_back !== 'boolean' ||
    !(pending === null || (isLayoutId(pending) && profiles.includes(pending))) ||
    !isDimension(cols) ||
    !isDimension(rows) ||
    !isDimension(dock_cols) ||
    !isDimension(dock_rows) ||
    (dock_cols === 0) !== (dock_rows === 0)
  )
    return;
  if (profile === '') {
    if (page !== '' || cols || rows || dock_cols || dock_rows || pinned || pending || can_back)
      return;
  } else if (
    !isLayoutId(profile) ||
    !profiles.includes(profile) ||
    !isLayoutId(page) ||
    !cols ||
    !rows
  )
    return;
  const info: LayoutInfo = {
    profile,
    profiles,
    page,
    title,
    pending,
    pinned,
    auto,
    defer,
    cols,
    rows,
    dock_cols,
    dock_rows,
    can_back,
  };
  if (Object.keys(value).length !== Object.keys(info).length) return;
  return info;
}

export function isDelta(value: unknown): value is StateDelta {
  return (
    isObject(value) &&
    typeof value.stream === 'string' &&
    isSequence(value.seq) &&
    validEntries(value.changes)
  );
}

const tones = new Set<unknown>([
  'neutral',
  'accent',
  'positive',
  'warning',
  'danger',
] satisfies Tone[]);
const activities = new Set<unknown>(['idle', 'pending', 'done', 'failed'] satisfies Activity[]);

function isControl(value: unknown): value is ControlRender {
  if (!isObject(value) || typeof value.control !== 'string' || !isObject(value.content))
    return false;
  const content = value.content;
  return (
    content.type === 'clear' ||
    (content.type === 'rich' &&
      typeof content.label === 'string' &&
      (content.icon === undefined || typeof content.icon === 'string') &&
      typeof content.active === 'boolean' &&
      typeof content.available === 'boolean' &&
      tones.has(content.tone) &&
      activities.has(content.activity))
  );
}

export function isRenderDiff(value: unknown): value is RenderDiff {
  return (
    isObject(value) &&
    typeof value.surface === 'string' &&
    isSequence(value.seq) &&
    value.seq > 0 &&
    Array.isArray(value.controls) &&
    value.controls.every(isControl)
  );
}
