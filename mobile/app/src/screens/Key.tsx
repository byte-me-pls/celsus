import { useEffect, useState } from 'react';
import { Pressable, StyleSheet, Text, View } from 'react-native';
import * as SecureStore from 'expo-secure-store';

import { colors, fonts } from '../theme';
import { useNav } from '../nav';
import { Cap, Card, Field, Primary, Radio, Row, Screen, Secondary, useNotBuilt } from '../ui';

/** The one item in the phone's secure storage: the key and what goes with it, as JSON. */
const ITEM = 'celsus.own-key';

type Provider = 'hosted' | 'compatible' | 'home';

type Stored = { provider: Provider; address: string; model: string; key: string };

const providers: { value: Provider; name: string; note: string }[] = [
  { value: 'hosted', name: 'Hosted provider', note: 'A service that gives free credit' },
  { value: 'compatible', name: 'OpenAI-compatible address', note: 'Your own account, or a server at work' },
  { value: 'home', name: 'A model on your home network', note: 'Ollama or LM Studio on your computer' },
];

async function read(): Promise<Stored | null> {
  try {
    const raw = await SecureStore.getItemAsync(ITEM);
    if (!raw) return null;
    const saved = JSON.parse(raw) as Partial<Stored>;
    if (typeof saved.key !== 'string' || saved.key === '') return null;
    return {
      provider: providers.some((p) => p.value === saved.provider) ? (saved.provider as Provider) : 'hosted',
      address: typeof saved.address === 'string' ? saved.address : '',
      model: typeof saved.model === 'string' ? saved.model : '',
      key: saved.key,
    };
  } catch {
    // Unreadable storage is treated as no key: the reader can paste it again.
    return null;
  }
}

/** Whether the reader has put a key of their own in the phone's secure storage. */
export async function hasOwnKey(): Promise<boolean> {
  return (await read()) !== null;
}

/** Where the reader connects a model provider of their own. The key never leaves the secure storage. */
export function Key() {
  const nav = useNav();
  const { notice, say, tell } = useNotBuilt();
  const [loaded, setLoaded] = useState(false);
  // The last four characters of the stored key, or null when none is stored. The key itself is not kept
  // in the screen's state, so it cannot be shown again.
  const [ending, setEnding] = useState<string | null>(null);
  const [provider, setProvider] = useState<Provider>('hosted');
  const [address, setAddress] = useState('');
  const [model, setModel] = useState('');
  const [typed, setTyped] = useState('');
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let alive = true;
    void read().then((saved) => {
      if (!alive) return;
      if (saved) {
        setEnding(saved.key.slice(-4));
        setProvider(saved.provider);
        setAddress(saved.address);
        setModel(saved.model);
      }
      setLoaded(true);
    });
    return () => {
      alive = false;
    };
  }, []);

  const save = async () => {
    const fresh = typed.trim();
    if (fresh === '' && ending === null) {
      tell('Paste your key first.');
      return;
    }
    setBusy(true);
    try {
      // With the field left empty, the stored key is kept and only what stands beside it changes.
      const key = fresh !== '' ? fresh : (await read())?.key;
      if (!key) {
        setEnding(null);
        tell('The stored key could not be read. Paste it again.');
        return;
      }
      const next: Stored = { provider, address: address.trim(), model: model.trim(), key };
      await SecureStore.setItemAsync(ITEM, JSON.stringify(next));
      setTyped('');
      setEnding(key.slice(-4));
      nav.back();
    } catch {
      tell('The key could not be stored on this phone.');
    } finally {
      setBusy(false);
    }
  };

  const removeKey = async () => {
    setBusy(true);
    try {
      await SecureStore.deleteItemAsync(ITEM);
      setEnding(null);
      setTyped('');
      tell('The key was removed from this phone.');
    } catch {
      tell('The key could not be removed.');
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <Screen
        title="Your own key"
        footer={
          <View style={styles.buttons}>
            <Secondary label="Test connection" onPress={() => say('Testing the connection')} style={styles.button} />
            <Primary
              label={ending !== null && typed.trim() !== '' ? 'Replace' : 'Save'}
              onPress={() => void save()}
              disabled={busy || !loaded}
              style={[styles.button, styles.save]}
            />
          </View>
        }
      >
        <Text style={styles.intro}>
          Connect your own model provider and translations use none of your pages. The key is kept only in the secure
          storage of this phone. Translating with it is not built yet.
        </Text>

        {ending !== null && (
          <Card>
            <Row
              first
              label="A key is stored"
              sub={`Ends in ${ending}. It is not shown again.`}
              right={
                <Pressable
                  onPress={() => void removeKey()}
                  disabled={busy}
                  accessibilityRole="button"
                  style={({ pressed }) => [styles.remove, pressed && styles.pressed]}
                >
                  <Text style={styles.removeText}>Remove</Text>
                </Pressable>
              }
            />
          </Card>
        )}

        <Cap>Provider</Cap>
        <Card>
          <View accessibilityRole="radiogroup" accessibilityLabel="Provider">
            {providers.map((p, i) => (
              <Pressable
                key={p.value}
                onPress={() => setProvider(p.value)}
                accessibilityRole="radio"
                accessibilityState={{ selected: provider === p.value }}
              >
                <Row first={i === 0} label={p.name} sub={p.note} left={<Radio on={provider === p.value} />} />
              </Pressable>
            ))}
          </View>
        </Card>

        <View style={styles.labelled}>
          <Text style={styles.label}>Address</Text>
          <Field
            value={address}
            onChangeText={setAddress}
            placeholder="The provider's address"
            accessibilityLabel="Address"
            keyboardType="url"
            autoCapitalize="none"
            autoCorrect={false}
          />
        </View>
        <View style={styles.labelled}>
          <Text style={styles.label}>Key</Text>
          <Field
            value={typed}
            onChangeText={setTyped}
            placeholder={ending !== null ? 'Paste a new key to replace it' : 'Paste your key'}
            accessibilityLabel="Key"
            secureTextEntry
            autoCapitalize="none"
            autoCorrect={false}
            autoComplete="off"
          />
        </View>
        <View style={styles.labelled}>
          <Text style={styles.label}>Model</Text>
          <Field
            value={model}
            onChangeText={setModel}
            placeholder="The model's name"
            accessibilityLabel="Model"
            autoCapitalize="none"
            autoCorrect={false}
          />
        </View>
      </Screen>
      {notice}
    </>
  );
}

const styles = StyleSheet.create({
  intro: { marginHorizontal: 2, fontFamily: fonts.sans, fontSize: 14, lineHeight: 21, color: colors.ink2 },
  labelled: { gap: 6 },
  label: {
    marginHorizontal: 2,
    fontFamily: fonts.medium,
    fontSize: 12,
    lineHeight: 16,
    letterSpacing: 0.9,
    textTransform: 'uppercase',
    color: colors.soft,
  },
  buttons: { flexDirection: 'row', gap: 10 },
  button: { flex: 1 },
  save: { height: 50 },
  remove: { minHeight: 44, paddingHorizontal: 4, justifyContent: 'center' },
  removeText: { fontFamily: fonts.medium, fontSize: 14, color: '#ff9d8a' },
  pressed: { opacity: 0.6 },
});
