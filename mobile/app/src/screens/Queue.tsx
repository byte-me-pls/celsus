import { Pressable, StyleSheet, Text, View } from 'react-native';

import { Icon } from '../components/Icon';
import { languageName } from '../languages';
import { useNav } from '../nav';
import type { Job } from '../sample';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Bar, Cap, Card, Screen, Sub, number, text, useNotBuilt } from '../ui';

/** The colour the design gives a warning inside a row. */
const amber = '#fab219';

/** The Translations tab: what is being translated and what is done. */
export function Queue() {
  const nav = useNav();
  const { jobs } = useStore();
  const { notice, say } = useNotBuilt();

  const running = jobs.filter((j) => j.state !== 'done');
  const finished = jobs.filter((j) => j.state === 'done');

  const open = (job: Job) =>
    nav.push(job.leftOriginal ? { name: 'report', jobId: job.id } : { name: 'reader', bookId: job.bookId });

  return (
    <Screen heading="Translations" tabs>
      {jobs.length === 0 && (
        <>
          <View style={styles.rule} />
          <Text style={text.lead}>No translations yet.</Text>
          <Sub>
            Translations will be listed here, the ones in progress first and the finished ones under them. Translating is
            not built yet, so there is nothing to list.
          </Sub>
        </>
      )}

      {running.length > 0 && (
        <>
          <Cap>In progress · {running.length}</Cap>
          <Card>
            {running.map((job, i) => {
              const paused = job.state === 'paused';
              return (
                <View key={job.id} style={[styles.running, i > 0 && styles.line]}>
                  <View style={styles.runningText}>
                    <View>
                      <Text style={styles.title}>{job.title}</Text>
                      <Sub>
                        {languageName(job.language)} · page {number(job.page)} / {number(job.pages)}
                        {paused ? ' · paused' : ''}
                      </Sub>
                    </View>
                    <Bar percent={job.pages > 0 ? (job.page / job.pages) * 100 : 0} />
                  </View>
                  <Pressable
                    onPress={() => say(paused ? 'Resuming a translation' : 'Pausing a translation')}
                    accessibilityRole="button"
                    accessibilityLabel={`${paused ? 'Resume' : 'Pause'} translation of ${job.title}`}
                    style={({ pressed }) => [styles.pause, pressed && styles.pressed]}
                  >
                    <Icon name={paused ? 'play' : 'pause'} color={colors.ink} size={18} weight={2} />
                  </Pressable>
                </View>
              );
            })}
          </Card>
        </>
      )}

      {finished.length > 0 && (
        <>
          <Cap>Finished</Cap>
          <Card>
            {finished.map((job, i) => (
              <Pressable
                key={job.id}
                onPress={() => open(job)}
                accessibilityRole="button"
                style={({ pressed }) => [styles.finished, i > 0 && styles.line, pressed && styles.pressed]}
              >
                <View style={styles.finishedText}>
                  <Text style={styles.label}>{job.title}</Text>
                  <Sub>
                    {[languageName(job.language), `${number(job.pages)} ${job.pages === 1 ? 'page' : 'pages'}`, job.when]
                      .filter(Boolean)
                      .join(' · ')}
                  </Sub>
                  {!!job.leftOriginal && (
                    <Sub style={{ color: amber }}>
                      {number(job.leftOriginal)} {job.leftOriginal === 1 ? 'block' : 'blocks'} left in the original, see
                      report
                    </Sub>
                  )}
                </View>
                <Icon name="chevron" color={colors.soft} size={18} />
              </Pressable>
            ))}
          </Card>
        </>
      )}

      {jobs.some((j) => j.sample) && (
        <Sub style={styles.aside}>These are sample translations, shown with the sample library. Nothing is being translated.</Sub>
      )}
      {notice}
    </Screen>
  );
}

const styles = StyleSheet.create({
  rule: { height: StyleSheet.hairlineWidth, backgroundColor: colors.line2, marginTop: 12, marginBottom: 4 },
  line: { borderTopWidth: 1, borderTopColor: colors.raised2 },
  pressed: { opacity: 0.6 },
  running: { flexDirection: 'row', alignItems: 'center', gap: 12, minHeight: 92, paddingVertical: 6, paddingHorizontal: 14 },
  runningText: { flex: 1, minWidth: 0, gap: 8 },
  title: { fontFamily: fonts.medium, fontSize: 15, lineHeight: 20, color: colors.ink },
  pause: { width: 44, height: 44, borderRadius: 22, backgroundColor: colors.raised2, alignItems: 'center', justifyContent: 'center' },
  finished: { flexDirection: 'row', alignItems: 'center', gap: 12, minHeight: 64, paddingVertical: 6, paddingHorizontal: 14 },
  finishedText: { flex: 1, minWidth: 0 },
  label: { fontFamily: fonts.sans, fontSize: 15, lineHeight: 20, color: colors.ink },
  aside: { marginHorizontal: 2 },
});
