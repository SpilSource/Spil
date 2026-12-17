import { expectTypeOf } from 'vitest';
import type {
  ErrorObject,
  Hello,
  JsonValue,
  Message,
  Notification,
  NotificationMethods,
  Request,
  RequestMethods,
  Response,
  StateDelta,
  Welcome,
} from '$lib/gen';

expectTypeOf<Message>().toEqualTypeOf<Request | Notification | Response>();

type WireResponse = { jsonrpc: '2.0'; id: string | number | null } & (
  { result: JsonValue } | { error: ErrorObject }
);
expectTypeOf<Response>().toEqualTypeOf<WireResponse>();

expectTypeOf<RequestMethods['session.hello']>().toEqualTypeOf<{ params: Hello; result: Welcome }>();
expectTypeOf<NotificationMethods['state.delta']>().toEqualTypeOf<{ params: StateDelta }>();
expectTypeOf<keyof RequestMethods>().extract<keyof NotificationMethods>().toBeNever();
