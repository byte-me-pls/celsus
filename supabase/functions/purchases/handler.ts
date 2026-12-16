/**
 * What readers buy in the app stores, as RevenueCat tells of it: its webhook, which adds pages to the reader's
 * allowance when a pack is bought or a month of the plan is paid for, and takes them away when the plan ends or
 * a pack is paid back.
 *
 * - every request must carry the secret set in RevenueCat as the webhook's Authorization header;
 * - the reader is the RevenueCat app user id, which the app sets to their Supabase user id before it sells
 *   anything;
 * - each event is recorded once, however often it is sent (RevenueCat sends again what was not answered 200);
 * - purchases made in the stores' test environments count only where that is allowed.
 *
 * Everything outside, the database, is handed in as `Deps`, so that this can be tested without it.
 */

export type Kind = 'pack' | 'plan' | 'plan_end' | 'refund';

export type Deps = {
  /** The secret RevenueCat sends, as `Authorization: Bearer <secret>`. */
  secret: string;
  /** The store products that are packs of pages, and those that are the monthly plan. */
  packs: string[];
  plans: string[];
  /** Count purchases made in the stores' test environments: for trying the app before it is released. */
  sandbox: boolean;
  /** Record an event once; says whether it was new. Throws with the database's message if it refuses. */
  record: (event: string, user: string, kind: Kind, product: string, until: Date | null) => Promise<boolean>;
};

const headers = { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' };
const answer = (status: number, body: unknown) => new Response(JSON.stringify(body), { status, headers });

/** Whether two strings are the same, taking as long whatever they hold. */
function same(a: string, b: string): boolean {
  const x = new TextEncoder().encode(a);
  const y = new TextEncoder().encode(b);
  let differ = x.length ^ y.length;
  for (let i = 0; i < Math.max(x.length, y.length); i++) differ |= (x[i] ?? 0) ^ (y[i] ?? 0);
  return differ === 0;
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** A subscription on Google Play is named with its base plan after a colon: `celsus_monthly_1000:monthly`. */
const productOf = (id: string) => id.split(':')[0];

/** What an event does to an allowance, if anything. */
export function kindOf(event: Record<string, unknown>, deps: Pick<Deps, 'packs' | 'plans'>): Kind | null {
  const product = productOf(String(event.product_id ?? ''));
  const pack = deps.packs.includes(product);
  const plan = deps.plans.includes(product);
  const refunded = event.cancel_reason === 'CUSTOMER_SUPPORT';
  switch (event.type) {
    case 'NON_RENEWING_PURCHASE':
      return pack ? 'pack' : null;
    case 'INITIAL_PURCHASE':
    case 'RENEWAL':
    case 'SUBSCRIPTION_EXTENDED':
      return plan ? 'plan' : null;
    case 'EXPIRATION':
      return plan ? 'plan_end' : null;
    case 'CANCELLATION':
      // A plan cancelled runs to the end of what was paid; one paid back ends now.
      if (!refunded) return null;
      return pack ? 'refund' : plan ? 'plan_end' : null;
    default:
      return null;
  }
}

export async function handle(request: Request, deps: Deps): Promise<Response> {
  if (request.method !== 'POST') return answer(405, { error: 'POST only' });
  if (!deps.secret || !same(request.headers.get('authorization') ?? '', `Bearer ${deps.secret}`)) {
    return answer(401, { error: 'not allowed' });
  }
  const text = await request.text();
  if (text.length > 64 * 1024) return answer(413, { error: 'too large' });
  let body: { event?: Record<string, unknown> };
  try {
    body = JSON.parse(text);
  } catch {
    return answer(400, { error: 'not JSON' });
  }
  const event = body?.event;
  if (!event || typeof event !== 'object') return answer(400, { error: 'no event' });
  // What is answered 200 is not sent again: what is not for us is acknowledged, and only a failure to record
  // is not.
  if (event.environment === 'SANDBOX' && !deps.sandbox) return answer(200, { ignored: 'sandbox' });
  const kind = kindOf(event, deps);
  if (!kind) return answer(200, { ignored: String(event.type ?? 'unknown') });
  const id = String(event.id ?? '');
  const user = String(event.app_user_id ?? '');
  if (!id) return answer(400, { error: 'no event id' });
  if (!UUID.test(user)) return answer(200, { ignored: 'not a Celsus reader' });
  const expires = Number(event.expiration_at_ms);
  const until = kind === 'plan' && Number.isFinite(expires) && expires > 0 ? new Date(expires) : null;
  if (kind === 'plan' && !until) return answer(200, { ignored: 'no end' });
  try {
    const recorded = await deps.record(id, user, kind, productOf(String(event.product_id)), until);
    return answer(200, { recorded, kind });
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    // A reader who has since gone, or a plan that ended before it was told of, is no use sending again.
    if (/no_such_reader|plan_has_ended/.test(message)) return answer(200, { ignored: message });
    return answer(500, { error: 'not recorded' });
  }
}
