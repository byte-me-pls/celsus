import { useEffect, useRef, useState } from 'react';
import { Pressable, StyleSheet, Text, View } from 'react-native';

import { Probe, checkAddress } from '../engine';
import { explain } from '../library';
import { useNav } from '../nav';
import { type Kind, type Own, kinds, providerOf, readOwn, removeOwn, saveOwn } from '../provider';
import { colors, fonts } from '../theme';
import { Cap, Card, Field, Primary, Radio, Row, Screen, Secondary, Sub, useNotBuilt } from '../ui';

/** How long a provider is given to answer the test, in milliseconds. */
const TEST_WAIT = 40_000;

/** Where the reader connects a model provider of their own. The key never leaves the secure storage. */
export function Key() {
  const nav = useNav();
  const { notice, tell } = useNotBuilt();
  const [loaded, setLoaded] = useState(false);
  // The last four characters of the stored key, or null when none is stored. The key itself is not kept
  // in the screen's state, so it cannot be shown again.
  const [ending, setEnding] = useState<string | null>(null);
  const [provider, setProvider] = useState<Kind>('hosted');
  const [address, setAddress] = useState('');
  const [model, setModel] = useState('');
  const [typed, setTyped] = useState('');
  const [busy, setBusy] = useState(false);
  const [testing, setTesting] = useState(false);
  const [tested, setTested] = useState<{ ok: boolean; message: string } | null>(null);
  const timer = useRef<ReturnType<typeof setInterval> | null>(null);

  useEffect(() => {
    let alive = true;
    void readOwn().then((saved) => {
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
      if (timer.current) clearInterval(timer.current);
    };
  }, []);

  /**
   * What is on the screen as a provider to save or to test, with the address checked by the engine: it takes
   * https, and plain http only for this phone or, for a model at home, the home network. Null, with the reason
   * said, when something is missing or not allowed.
   */
  const entered = async (): Promise<Own | null> => {
    const fresh = typed.trim();
    // With the field left empty, the stored key is kept and only what stands beside it changes.
    const key = fresh !== '' ? fresh : (await readOwn())?.key;
    if (!key) {
      if (ending !== null) setEnding(null);
      tell(ending !== null ? 'The stored key could not be read. Paste it again.' : 'Paste your key first.');
      return null;
    }
    if (address.trim() === '' || model.trim() === '') {
      tell(address.trim() === '' ? "Give the provider's address." : "Give the model's name.");
      return null;
    }
    try {
      const tidy = checkAddress(address, provider === 'home');
      return { provider, address: tidy, model: model.trim(), key };
    } catch (error) {
      tell(`That address cannot be used: ${explain(error)}.`);
      return null;
    }
  };

  const save = async () => {
    setBusy(true);
    try {
      const next = await entered();
      if (!next) return;
      await saveOwn(next);
      setTyped('');
      setEnding(next.key.slice(-4));
      nav.back();
    } catch {
      tell('The key could not be stored on this phone.');
    } finally {
      setBusy(false);
    }
  };

  /** Ask the provider whether it is there and takes the key. Nothing is spent and nothing is saved. */
  const test = async () => {
    if (testing) return;
    const own = await entered();
    if (!own) return;
    setTested(null);
    setTesting(true);
    try {
      const probe = Probe.ask(providerOf(own)) as Probe;
      const started = Date.now();
      timer.current = setInterval(() => {
        const answer = probe.answer();
        if (!answer && Date.now() - started < TEST_WAIT) return;
        if (timer.current) clearInterval(timer.current);
        timer.current = null;
        probe.uniffiDestroy();
        setTesting(false);
        setTested(answer ?? { ok: false, message: 'No answer came in time.' });
      }, 300);
    } catch (error) {
      setTesting(false);
      setTested({ ok: false, message: explain(error) });
    }
  };

  const removeKey = async () => {
    setBusy(true);
    try {
      await removeOwn();
      setEnding(null);
      setTyped('');
      setTested(null);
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
            <Secondary label={testing ? 'Testing…' : 'Test connection'} onPress={() => void test()} style={styles.button} />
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
          Connect your own model provider and translations are made by it. The key is kept only in the secure storage
          of this phone, and is sent to the address below and nowhere else. Without one, the test provider inside
          the app is used, which translates nothing.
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
            {kinds.map((p, i) => (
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
            placeholder={provider === 'home' ? 'http://192.168.1.20:11434/v1' : 'https://api.openai.com/v1'}
            accessibilityLabel="Address"
            keyboardType="url"
            autoCapitalize="none"
            autoCorrect={false}
          />
          <Sub style={styles.hint}>
            {provider === 'home'
              ? 'A model at home is reached without encryption. Use it only on a network you trust: anyone on it can read what is sent.'
              : 'Must start with https://, so that the key and the text are encrypted on the way.'}
          </Sub>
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
        {tested && (
          <Text accessibilityLiveRegion="polite" style={[styles.tested, { color: tested.ok ? colors.ink2 : '#ff9d8a' }]}>
            {tested.message}
          </Text>
        )}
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
  hint: { marginHorizontal: 2 },
  tested: { marginHorizontal: 2, fontFamily: fonts.sans, fontSize: 14, lineHeight: 21 },
  buttons: { flexDirection: 'row', gap: 10 },
  button: { flex: 1 },
  save: { height: 50 },
  remove: { minHeight: 44, paddingHorizontal: 4, justifyContent: 'center' },
  removeText: { fontFamily: fonts.medium, fontSize: 14, color: '#ff9d8a' },
  pressed: { opacity: 0.6 },
});
