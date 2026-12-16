/**
 * The `purchases` function as Supabase runs it: RevenueCat's webhook. The work is done in `handler.ts`.
 *
 * Settings (`supabase secrets set ...`): REVENUECAT_WEBHOOK_SECRET, the value RevenueCat is set to send after
 * `Bearer ` in the Authorization header. PACK_PRODUCTS and PLAN_PRODUCTS list the store products, separated by
 * commas, if they are not named `celsus_pages_1000` and `celsus_monthly_1000`; ALLOW_SANDBOX=true counts test
 * purchases. SUPABASE_URL and SUPABASE_SERVICE_ROLE_KEY are given by Supabase.
 *
 * It is called by RevenueCat, not by a signed-in reader: deploy it with `--no-verify-jwt`.
 */
import { type Deps, handle } from './handler.ts';

const project = Deno.env.get('SUPABASE_URL')!.replace(/\/+$/, '');
const serviceKey = Deno.env.get('SUPABASE_SERVICE_ROLE_KEY')!;
const list = (name: string, fallback: string) =>
  (Deno.env.get(name) ?? fallback).split(',').map((s) => s.trim()).filter(Boolean);

const deps: Deps = {
  secret: Deno.env.get('REVENUECAT_WEBHOOK_SECRET') ?? '',
  packs: list('PACK_PRODUCTS', 'celsus_pages_1000'),
  plans: list('PLAN_PRODUCTS', 'celsus_monthly_1000'),
  sandbox: Deno.env.get('ALLOW_SANDBOX') === 'true',
  record: async (event, user, kind, product, until) => {
    const response = await fetch(`${project}/rest/v1/rpc/record_purchase`, {
      method: 'POST',
      headers: { apikey: serviceKey, Authorization: `Bearer ${serviceKey}`, 'Content-Type': 'application/json' },
      body: JSON.stringify({
        p_event: event,
        p_user: user,
        p_kind: kind,
        p_product: product,
        p_until: until?.toISOString() ?? null,
      }),
    });
    const text = await response.text();
    if (!response.ok) {
      let message = text;
      try {
        message = String(JSON.parse(text).message ?? text);
      } catch {
        // The status alone, then.
      }
      throw new Error(message || `record_purchase answered ${response.status}`);
    }
    return JSON.parse(text) === true;
  },
};

Deno.serve((request) => handle(request, deps));
