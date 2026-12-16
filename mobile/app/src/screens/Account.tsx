import { type ReactNode, useEffect, useState } from 'react';
import { Alert, Pressable, StyleSheet, Text, View } from 'react-native';

import { Icon } from '../components/Icon';
import { engineVersion } from '../engine';
import { languageName } from '../languages';
import { useNav } from '../nav';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Card, Row, Screen, Sub, Toggle, number, text, useNotBuilt } from '../ui';
import { hasOwnKey } from '../provider';
import { allLeft, offered, pagesOf } from '../service';
import { useReadingModels } from '../reading';

/** The engine is native code; if it cannot answer, the About text says so rather than breaking the tab. */
function version(): string | null {
  try {
    return engineVersion();
  } catch {
    return null;
  }
}

/** A row that opens a few paragraphs under itself, inside the same card. */
function Section({ label, open, onToggle, children }: { label: string; open: boolean; onToggle: () => void; children: ReactNode }) {
  return (
    <>
      <Pressable
        onPress={onToggle}
        accessibilityRole="button"
        accessibilityState={{ expanded: open }}
        style={({ pressed }) => [styles.sectionRow, pressed && styles.pressed]}
      >
        <Text style={styles.sectionLabel}>{label}</Text>
        <View style={open ? styles.turned : undefined}>
          <Icon name="chevron" color={colors.soft} size={18} />
        </View>
      </Pressable>
      {open && <View style={styles.sectionBody}>{children}</View>}
    </>
  );
}

/** The Account tab: who is signed in (nobody yet), the plan, and the app's settings. */
export function Account() {
  const nav = useNav();
  const { settings, set, account, allowance, signOut, deleteAccount } = useStore();
  const { notice, say, tell } = useNotBuilt();
  const [ownKey, setOwnKey] = useState<boolean | null>(null);
  const [open, setOpen] = useState<'sent' | 'about' | null>(null);

  // This screen is mounted afresh on coming back from the key screen, so asking once is enough.
  useEffect(() => {
    let alive = true;
    void hasOwnKey().then((has) => alive && setOwnKey(has));
    return () => {
      alive = false;
    };
  }, []);

  const engine = version();
  const scans = useReadingModels();

  return (
    <>
      <Screen heading="Account" tabs>
        <Card>
          <Row
            first
            minHeight={76}
            label={account ? account.email : 'Not signed in'}
            sub={
              account
                ? allowance
                  ? `About ${number(pagesOf(allLeft(allowance)))} pages left to translate`
                  : 'Signed in to Celsus'
                : 'Your books are kept on this phone.'
            }
            left={
              <View style={styles.avatar}>
                <Icon name="account" color={colors.ember} size={24} />
              </View>
            }
            right={
              account === undefined ? undefined : (
                <Pressable
                  onPress={() => {
                    if (account) void signOut().then(() => tell('Signed out on this phone.'));
                    else if (offered) nav.push({ name: 'signIn' });
                    else say('Signing in');
                  }}
                  accessibilityRole="button"
                  style={({ pressed }) => [styles.signIn, pressed && styles.pressed]}
                >
                  <Text style={styles.signInText}>{account ? 'Sign out' : 'Sign in'}</Text>
                </Pressable>
              )
            }
          />
        </Card>

        <Card>
          <Row
            first
            minHeight={64}
            label="Plans"
            sub={account ? 'Free: some pages every month' : 'No plan yet'}
            chevron
            onPress={() => nav.push({ name: 'plans' })}
          />
        </Card>

        <Card>
          <Row
            first
            label="Your own key"
            end={ownKey === null ? '' : ownKey ? 'On' : 'Off'}
            chevron
            onPress={() => nav.push({ name: 'key' })}
          />
          <Row
            label="Sync across devices"
            sub="Only your book list and reading position"
            right={
              <Toggle
                label="Sync across devices"
                value={settings.sync}
                onChange={(sync) => {
                  set({ sync });
                  if (sync) tell('Syncing is not built yet. Your choice is kept for when it is.');
                }}
              />
            }
          />
          <Row
            label="Default target language"
            end={languageName(settings.target)}
            chevron
            onPress={() => nav.push({ name: 'languages' })}
          />
          <Row label="Reading settings" chevron onPress={() => nav.push({ name: 'readerSettings' })} />
          <Row
            label="Scanned pages"
            end={scans.ready ? 'Ready' : scans.fetching ? 'Downloading' : 'Off'}
            chevron
            onPress={() => nav.push({ name: 'scans' })}
          />
          <Row label="App language" end="English" chevron onPress={() => say('Choosing another app language')} />
          <Section
            label="What is sent, what stays on your phone"
            open={open === 'sent'}
            onToggle={() => setOpen(open === 'sent' ? null : 'sent')}
          >
            <Sub>
              Stays on your phone: the PDF itself and its layout, meaning where every line, table, formula and figure
              sits on the page.
            </Sub>
            <Sub>
              Sent when you translate: only the text to translate. With your own key it goes to the address you gave;
              signed in, to Celsus's service, which passes it to the model and keeps none of it. With the test
              provider nothing leaves your phone.
            </Sub>
          </Section>
          <Section label="About and licences" open={open === 'about'} onToggle={() => setOpen(open === 'about' ? null : 'about')}>
            <Text style={text.body}>Celsus</Text>
            <Sub>Reads PDFs and keeps every page laid out as it was.</Sub>
            <Sub>Released under the MIT licence.</Sub>
            <Sub>{engine !== null ? `Engine version ${engine}` : 'The engine version could not be read.'}</Sub>
          </Section>
        </Card>

        {account && (
          <Card>
            <Row
              first
              label="Delete account"
              subColor="#fab219"
              sub="Your allowance and purchases at Celsus go; your books stay on this phone"
              onPress={() =>
                Alert.alert('Delete your account?', 'Pages left and plans bought are lost. This cannot be undone. A monthly plan is ended in the store, not here.', [
                  { text: 'Cancel', style: 'cancel' },
                  {
                    text: 'Delete',
                    style: 'destructive',
                    onPress: () =>
                      void deleteAccount()
                        .then(() => tell('The account is deleted.'))
                        .catch((error: unknown) => tell(`The account could not be deleted. ${error instanceof Error ? error.message : ''}`)),
                  },
                ])
              }
            />
          </Card>
        )}

        <Card>
          <Row
            first
            label="Sample library"
            sub="Made-up books, to look around"
            right={<Toggle label="Sample library" value={settings.sample} onChange={(sample) => set({ sample })} />}
          />
        </Card>
      </Screen>
      {notice}
    </>
  );
}

const styles = StyleSheet.create({
  avatar: {
    width: 48,
    height: 48,
    borderRadius: 24,
    backgroundColor: colors.line,
    alignItems: 'center',
    justifyContent: 'center',
  },
  signIn: { minHeight: 44, paddingHorizontal: 6, justifyContent: 'center' },
  signInText: { fontFamily: fonts.medium, fontSize: 14, color: colors.ember },
  // The same measures as the shared Row, which cannot hold a turning arrow or a body under it.
  sectionRow: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 12,
    minHeight: 52,
    paddingVertical: 6,
    paddingHorizontal: 14,
    borderTopWidth: 1,
    borderTopColor: colors.raised2,
  },
  sectionLabel: { flex: 1, fontFamily: fonts.sans, fontSize: 15, lineHeight: 20, color: colors.ink },
  turned: { transform: [{ rotate: '90deg' }] },
  sectionBody: { paddingHorizontal: 14, paddingBottom: 14, gap: 8 },
  pressed: { opacity: 0.6 },
});
