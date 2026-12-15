/**
 * The `translate` function as Supabase runs it. The work is done in `handler.ts`; this connects it to the
 * project's sign-in and database, over their HTTP API, and to the model. It imports nothing from outside.
 *
 * Settings (`supabase secrets set ...`): UPSTREAM_URL, UPSTREAM_KEY and UPSTREAM_MODEL name the model Celsus
 * pays for; UPSTREAM_TOKENS_FIELD, UPSTREAM_EXTRA and UPSTREAM_WAIT_SECONDS are optional. SUPABASE_URL and
 * SUPABASE_SERVICE_ROLE_KEY are given by Supabase.
 */
import { type Deps, handle, upstreamFrom } from './handler.ts';

const project = Deno.env.get('SUPABASE_URL')!.replace(/\/+$/, '');
const serviceKey = Deno.env.get('SUPABASE_SERVICE_ROLE_KEY')!;

/** Call a database function with the service role. Throws with the database's message if it refuses. */
async function rpc(name: string, args: Record<string, unknown>): Promise<unknown> {
  const response = await fetch(`${project}/rest/v1/rpc/${name}`, {
    method: 'POST',
    headers: { apikey: serviceKey, Authorization: `Bearer ${serviceKey}`, 'Content-Type': 'application/json' },
    body: JSON.stringify(args),
  });
  const text = await response.text();
  if (!response.ok) {
    let message = text;
    try {
      message = String(JSON.parse(text).message ?? text);
    } catch {
      // The status alone, then.
    }
    throw new Error(message || `${name} answered ${response.status}`);
  }
  return text ? JSON.parse(text) : null;
}

const deps: Deps = {
  userOf: async (token) => {
    // The sign-in service says whose token it is, and whether it is still good (not signed out, not expired).
    const response = await fetch(`${project}/auth/v1/user`, {
      headers: { apikey: serviceKey, Authorization: `Bearer ${token}` },
    });
    if (!response.ok) return null;
    const user = (await response.json()) as { id?: unknown; role?: unknown };
    return typeof user.id === 'string' && user.role === 'authenticated' ? user.id : null;
  },
  reserve: async (user, characters) => String(await rpc('reserve_characters', { p_user: user, p_characters: characters })),
  settle: async (id, ok, usage) => {
    await rpc('settle_usage', {
      p_id: id,
      p_ok: ok,
      p_model: usage?.model ?? null,
      p_prompt_tokens: usage?.prompt ?? null,
      p_completion_tokens: usage?.completion ?? null,
    });
  },
  upstream: upstreamFrom((name) => Deno.env.get(name)),
};

Deno.serve((request) => handle(request, deps));
