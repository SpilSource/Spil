import type {
  Activity,
  ControlRender,
  RenderDiff,
  Scope,
  StateDelta,
  StateSnapshot,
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

export function isSnapshot(value: unknown): value is StateSnapshot {
  return (
    isObject(value) &&
    value.stream === 'mock' &&
    isSequence(value.seq) &&
    validEntries(value.entries)
  );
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
