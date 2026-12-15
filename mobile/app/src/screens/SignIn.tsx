import { useState } from 'react';
import { StyleSheet, Text, View } from 'react-native';

import { useNav } from '../nav';
import { ServiceError, offered, sendCode, verifyCode } from '../service';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Field, Primary, Screen, Secondary, Sub, useNotBuilt } from '../ui';

/** Sign in with a code sent by email. A reader who has no account gets one; there is no password. */
export function SignIn() {
  const nav = useNav();
  const store = useStore();
  const { notice, tell } = useNotBuilt();
  const [email, setEmail] = useState('');
  const [code, setCode] = useState('');
  const [sentTo, setSentTo] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const say = (error: unknown) => tell(error instanceof ServiceError ? error.message : 'Something went wrong. Try again.');

  const send = async () => {
    setBusy(true);
    try {
      await sendCode(email);
      setSentTo(email.trim());
      setCode('');
    } catch (error) {
      say(error);
    } finally {
      setBusy(false);
    }
  };

  const verify = async () => {
    if (!sentTo) return;
    setBusy(true);
    try {
      await verifyCode(sentTo, code);
      store.set({ welcomed: true });
      store.refreshAccount();
      nav.back();
    } catch (error) {
      say(error);
    } finally {
      setBusy(false);
    }
  };

  if (!offered) {
    return (
      <Screen title="Sign in">
        <Sub>This version of the app was built without a Celsus service to sign in to.</Sub>
        <Secondary label="Back" onPress={nav.back} />
      </Screen>
    );
  }

  return (
    <>
      <Screen
        title="Sign in"
        footer={
          sentTo ? (
            <View style={styles.buttons}>
              <Secondary label="Send again" onPress={() => void send()} style={styles.button} />
              <Primary label="Sign in" onPress={() => void verify()} disabled={busy} style={[styles.button, styles.tall]} />
            </View>
          ) : (
            <Primary label="Send me a code" onPress={() => void send()} disabled={busy} />
          )
        }
      >
        <Text style={styles.intro}>
          {sentTo
            ? `A code is on its way to ${sentTo}. It may take a minute, and may land among junk mail.`
            : 'We send a code to your email. There is no password, and nothing else is asked of you.'}
        </Text>
        <View style={styles.labelled}>
          <Text style={styles.label}>Email</Text>
          <Field
            value={email}
            onChangeText={(value) => {
              setEmail(value);
              setSentTo(null);
            }}
            placeholder="you@example.com"
            accessibilityLabel="Email"
            keyboardType="email-address"
            autoCapitalize="none"
            autoCorrect={false}
            autoComplete="email"
            textContentType="emailAddress"
          />
        </View>
        {sentTo && (
          <View style={styles.labelled}>
            <Text style={styles.label}>Code</Text>
            <Field
              value={code}
              onChangeText={setCode}
              placeholder="123456"
              accessibilityLabel="Code from the email"
              keyboardType="number-pad"
              autoComplete="one-time-code"
              textContentType="oneTimeCode"
              maxLength={10}
              autoFocus
            />
          </View>
        )}
        <Sub style={styles.aside}>
          Signed in, you translate with Celsus: no key to set up, and some pages free every month. Your PDFs still
          never leave your phone; only the text to translate is sent.
        </Sub>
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
  aside: { marginHorizontal: 2 },
  buttons: { flexDirection: 'row', gap: 10 },
  button: { flex: 1 },
  tall: { height: 50 },
});
