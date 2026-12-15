/**
 * The function on this computer, without Supabase: `deno run --allow-net --allow-env dev.ts`. The allowance is
 * kept in memory and there is one reader, whose token is CELSUS_DEV_TOKEN. The model is whatever UPSTREAM_URL
 * names, such as the test provider (`cargo run -p celsus-testapi`). For trying the app and the engine against
 * the function; not for anyone else to reach, so it listens on 127.0.0.1 alone.
 */
import { type Deps, handle, upstreamFrom } from './handler.ts';

const token = Deno.env.get('CELSUS_DEV_TOKEN') ?? '';
if (token.length < 16) throw new Error('set CELSUS_DEV_TOKEN to at least 16 characters');
const port = Number(Deno.env.get('PORT') ?? '8790');
let left = Number(Deno.env.get('CELSUS_DEV_CHARACTERS') ?? '36000');
const reserved = new Map<string, number>();

const deps: Deps = {
  userOf: (given) => Promise.resolve(given === token ? 'dev-reader' : null),
  reserve: (_user, characters) => {
    if (characters > left) return Promise.reject(new Error('out_of_credit'));
    left -= characters;
    const id = crypto.randomUUID();
    reserved.set(id, characters);
    return Promise.resolve(id);
  },
  settle: (id, ok) => {
    const characters = reserved.get(id) ?? 0;
    reserved.delete(id);
    if (!ok) left += characters;
    console.log(`${ok ? 'used' : 'gave back'} ${characters} characters, ${left} left`);
    return Promise.resolve();
  },
  upstream: upstreamFrom((name) => Deno.env.get(name)),
};

Deno.serve({ hostname: '127.0.0.1', port }, (request) => handle(request, deps));
