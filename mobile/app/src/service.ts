import * as SecureStore from 'expo-secure-store';

/**
 * Celsus's own service: signing in with a code sent by email, the reader's allowance, and the address the engine
 * sends translations to. It is a Supabase project, spoken to over its plain HTTP API.
 *
 * The project is named at build time by EXPO_PUBLIC_SUPABASE_URL and EXPO_PUBLIC_SUPABASE_ANON_KEY. The anon
 * key is public by design: what it may do is limited by the project's rules, not by keeping it secret. Without
 * them the service is not offered and the app works as before.
 */
const URL_ = (process.env.EXPO_PUBLIC_SUPABASE_URL ?? '').replace(/\/+$/, '');
const ANON = process.env.EXPO_PUBLIC_SUPABASE_ANON_KEY ?? '';

/** Whether this build knows a Celsus service to sign in to. */
export const offered = /^https:\/\/[^/?#@\s]+$/.test(URL_) && ANON.length > 0;

/** Characters a page is counted as, to speak of pages rather than characters. */
export const PAGE = 1_800;

/** About how many pages `characters` are; never zero for some text. */
export const pagesOf = (characters: number) => (characters <= 0 ? 0 : Math.max(1, Math.round(characters / PAGE)));

/** The one item in the secure storage: who is signed in, and the token that keeps them signed in. */
const ITEM = 'celsus.session';

type Kept = { refresh: string; email: string; user: string };

/** The access token lives in memory alone and is fetched again when the app starts. */
let access: { token: string; until: number } | null = null;

/** A signed-in reader: their email, and their id at the service, which is who their purchases are for. */
export type Account = { email: string; id: string };

export class ServiceError extends Error {}

async function call(path: string, body: unknown, token?: string): Promise<unknown> {
  if (!offered) throw new ServiceError('This version of the app has no Celsus service to sign in to.');
  let response: Response;
  try {
    response = await fetch(`${URL_}${path}`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', apikey: ANON, Authorization: `Bearer ${token ?? ANON}` },
      body: JSON.stringify(body),
    });
  } catch {
    throw new ServiceError('The Celsus service could not be reached. Check the connection.');
  }
  const text = await response.text();
  let value: Record<string, unknown> = {};
  try {
    value = JSON.parse(text);
  } catch {
    // An answer that is not JSON says nothing more than its status.
  }
  if (!response.ok) {
    const said = [value.msg, value.message, value.error_description, value.error].find((v) => typeof v === 'string');
    throw new ServiceError(typeof said === 'string' ? said : `The service answered ${response.status}.`);
  }
  return value;
}

const plainEmail = (email: string) => email.trim().toLowerCase();

/** Send a sign-in code to `email`. A reader who has no account yet gets one. */
export async function sendCode(email: string): Promise<void> {
  const address = plainEmail(email);
  if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(address)) throw new ServiceError('That is not an email address.');
  await call('/auth/v1/otp', { email: address, create_user: true });
}

type Session = { access_token: string; refresh_token: string; expires_in: number; user: { id: string; email?: string } };

async function keep(session: Session, email: string): Promise<Account> {
  access = { token: session.access_token, until: Date.now() + session.expires_in * 1000 };
  const kept: Kept = { refresh: session.refresh_token, email, user: session.user.id };
  // Readable only while the phone is unlocked, and never carried to another phone by a backup.
  await SecureStore.setItemAsync(ITEM, JSON.stringify(kept), { keychainAccessible: SecureStore.WHEN_UNLOCKED_THIS_DEVICE_ONLY });
  return { email, id: session.user.id };
}

/** Sign in with the code that was sent to `email`. */
export async function verifyCode(email: string, code: string): Promise<Account> {
  const address = plainEmail(email);
  const token = code.replace(/\s/g, '');
  if (!/^\d{6,10}$/.test(token)) throw new ServiceError('The code is the digits in the email.');
  const session = (await call('/auth/v1/verify', { type: 'email', email: address, token })) as Session;
  return keep(session, address);
}

async function readKept(): Promise<Kept | null> {
  try {
    const raw = await SecureStore.getItemAsync(ITEM);
    if (!raw) return null;
    const kept = JSON.parse(raw) as Partial<Kept>;
    return typeof kept.refresh === 'string' && typeof kept.email === 'string' && typeof kept.user === 'string'
      ? (kept as Kept)
      : null;
  } catch {
    return null;
  }
}

/** Who is signed in on this phone, if anyone. */
export async function signedIn(): Promise<Account | null> {
  if (!offered) return null;
  const kept = await readKept();
  return kept ? { email: kept.email, id: kept.user } : null;
}

/**
 * A token that is good for at least the next ten minutes, fetched again when needed. Null when nobody is signed
 * in, or the sign-in has ended (the reader signed out elsewhere, or did not open the app for a long time).
 */
export async function freshToken(): Promise<string | null> {
  if (access && access.until - Date.now() > 10 * 60_000) return access.token;
  const kept = await readKept();
  if (!kept) return null;
  try {
    const session = (await call('/auth/v1/token?grant_type=refresh_token', { refresh_token: kept.refresh })) as Session;
    await keep(session, kept.email);
    return session.access_token;
  } catch (error) {
    // A refused token will not be taken later either; a lost connection may pass.
    if (error instanceof ServiceError && !/reach/.test(error.message)) await forget();
    return null;
  }
}

async function forget(): Promise<void> {
  access = null;
  await SecureStore.deleteItemAsync(ITEM).catch(() => {});
}

/** Delete the signed-in reader's account at the service, with their allowance and what they bought, and sign out. */
export async function deleteAccount(): Promise<void> {
  const token = await freshToken();
  if (!token) throw new ServiceError('Sign in again first, then delete the account.');
  await call('/rest/v1/rpc/delete_me', {}, token);
  await forget();
}

/** Sign out on this phone. The token is given up at the service too, where it can be reached. */
export async function signOut(): Promise<void> {
  const token = access?.token;
  if (token) await call('/auth/v1/logout?scope=local', {}, token).catch(() => {});
  await forget();
}

export type Allowance = {
  freeLeft: number;
  boughtLeft: number;
  freeEachMonth: number;
  resetsOn: string;
  /** What is left of the monthly plan's pages, and when the month paid for ends; empty without a plan. */
  planLeft: number;
  planUntil: string;
};

/** All that is left to translate, in characters. */
export const allLeft = (a: Allowance) => a.freeLeft + a.planLeft + a.boughtLeft;

/** What the signed-in reader has left to translate, in characters. */
export async function allowance(): Promise<Allowance | null> {
  const token = await freshToken();
  if (!token) return null;
  const rows = (await call('/rest/v1/rpc/my_allowance', {}, token)) as unknown;
  const row = Array.isArray(rows) ? (rows[0] as Record<string, unknown> | undefined) : undefined;
  if (!row) return null;
  return {
    freeLeft: Number(row.free_left) || 0,
    boughtLeft: Number(row.bought_left) || 0,
    freeEachMonth: Number(row.free_each_month) || 0,
    resetsOn: String(row.resets_on ?? ''),
    planLeft: Number(row.plan_left) || 0,
    planUntil: String(row.plan_until ?? ''),
  };
}

/** Where the engine sends translations, and the name of the model there. */
export const translateAddress = `${URL_}/functions/v1/translate/v1`;
export const MODEL = 'celsus';
