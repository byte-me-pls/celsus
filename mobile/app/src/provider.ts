import * as SecureStore from 'expo-secure-store';

import { type Provider, testProvider } from './engine';
import { MODEL, freshToken, translateAddress } from './service';

/** The one item in the phone's secure storage: the key and what goes with it, as JSON. */
const ITEM = 'celsus.own-key';

export type Kind = 'hosted' | 'compatible' | 'home';

/** The reader's own provider, as it is kept in the secure storage. */
export type Own = { provider: Kind; address: string; model: string; key: string };

export const kinds: { value: Kind; name: string; note: string }[] = [
  { value: 'hosted', name: 'Hosted provider', note: 'A service that gives free credit' },
  { value: 'compatible', name: 'OpenAI-compatible address', note: 'Your own account, or a server at work' },
  { value: 'home', name: 'A model on your home network', note: 'Ollama or LM Studio on your computer' },
];

export async function readOwn(): Promise<Own | null> {
  try {
    const raw = await SecureStore.getItemAsync(ITEM);
    if (!raw) return null;
    const saved = JSON.parse(raw) as Partial<Own>;
    if (typeof saved.key !== 'string' || saved.key === '') return null;
    return {
      provider: kinds.some((k) => k.value === saved.provider) ? (saved.provider as Kind) : 'hosted',
      address: typeof saved.address === 'string' ? saved.address : '',
      model: typeof saved.model === 'string' ? saved.model : '',
      key: saved.key,
    };
  } catch {
    // Unreadable storage is treated as no key: the reader can paste it again.
    return null;
  }
}

export async function saveOwn(own: Own): Promise<void> {
  // Readable only while the phone is unlocked, and never carried to another phone by a backup.
  await SecureStore.setItemAsync(ITEM, JSON.stringify(own), {
    keychainAccessible: SecureStore.WHEN_UNLOCKED_THIS_DEVICE_ONLY,
  });
}

export async function removeOwn(): Promise<void> {
  await SecureStore.deleteItemAsync(ITEM);
}

/** Whether the reader has put a key of their own in the phone's secure storage. */
export async function hasOwnKey(): Promise<boolean> {
  return (await readOwn()) !== null;
}

/** What the engine is told about the reader's own provider. Only a model at home may be spoken to unencrypted. */
export function providerOf(own: Own): Provider {
  return { address: own.address, key: own.key, model: own.model, localNetwork: own.provider === 'home' };
}

/** Who translates: the reader's own provider, Celsus's service, or the test provider inside the app. */
export type Via = 'own' | 'service' | 'test';

/** Where translations are sent, and who that is. */
export type Chosen = { provider: Provider; via: Via };

/**
 * The reader's own provider if they stored one, else Celsus's service if they are signed in, else the test
 * provider inside the app. Keys and tokens are read here and handed to the engine; they are kept nowhere else.
 */
export async function chooseProvider(): Promise<Chosen> {
  const own = await readOwn();
  if (own) return { provider: providerOf(own), via: 'own' };
  const token = await freshToken();
  if (token) {
    return { provider: { address: translateAddress, key: token, model: MODEL, localNetwork: false }, via: 'service' };
  }
  const test = testProvider();
  return { provider: { address: test.address, key: test.key, model: test.model, localNetwork: false }, via: 'test' };
}
