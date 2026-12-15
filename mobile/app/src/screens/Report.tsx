import { StyleSheet, Text, View } from 'react-native';

import { languageName } from '../languages';
import { useNav } from '../nav';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Cap, Card, Primary, Row, Screen, Secondary, Sub, number, text, useNotBuilt } from '../ui';

const amber = '#fab219';

/**
 * What the design's sample report says. It belongs to the sample translation alone: no real translation has
 * been made, so no real report exists.
 */
const sampleReport = {
  translated: 212,
  ocrPages: 2,
  left: [
    { where: 'Page 6 · Table 3.1, fourth row', why: 'Did not fit its cell even at the smallest size' },
    { where: 'Page 9 · Footnote 2', why: 'Did not fit even at the smallest size' },
    { where: 'Page 12 · Figure caption', why: 'The page typeface lacks a letter it needs' },
  ],
  fitted: [
    { label: '11 blocks set in smaller type', end: 'down to 82%' },
    { label: 'Paragraphs moved down on 4 pages', end: undefined },
  ],
};

/** What a finished translation could not do, and what it changed to make the rest fit. */
export function Report({ jobId }: { jobId: string }) {
  const nav = useNav();
  const { jobs, books } = useStore();
  const { notice, say } = useNotBuilt();
  const job = jobs.find((j) => j.id === jobId);

  if (!job) {
    return (
      <Screen title="Translation report">
        <View style={styles.rule} />
        <Text style={text.lead}>This translation is no longer listed.</Text>
        <Sub>Its report went with it.</Sub>
        <Secondary label="Back" onPress={nav.back} />
      </Screen>
    );
  }

  const book = books.find((b) => b.id === job.bookId);
  const into = languageName(job.language);
  const facts = `${book?.language ? `${book.language} → ${into}` : into} · ${number(job.pages)} ${job.pages === 1 ? 'page' : 'pages'}`;
  const open = () => nav.push({ name: 'reader', bookId: job.bookId });
  // The written-out sample is the one with blocks left over; only that job has anything to report.
  const sample = job.sample && job.leftOriginal ? sampleReport : null;

  return (
    <Screen
      title="Translation report"
      footer={
        <View style={styles.actions}>
          {sample && <Secondary label="Retry the rest" onPress={() => say('Retrying')} style={styles.action} />}
          <Primary label="Open document" onPress={open} style={[styles.action, { height: 50 }]} />
        </View>
      }
    >
      <Card style={styles.summary}>
        <View>
          <Text style={styles.title}>{job.title}</Text>
          <Sub>{facts}</Sub>
        </View>
        {sample && (
          <View style={styles.figures}>
            <Figure value={number(sample.translated)} label="blocks translated" />
            <Figure value={number(job.leftOriginal ?? 0)} label="left in original" color={amber} />
            <Figure value={number(sample.ocrPages)} label="pages read by OCR" />
          </View>
        )}
      </Card>

      {sample ? (
        <>
          <Sub style={styles.aside}>This is a sample report. It shows what a report will hold; no translation was made.</Sub>
          <Cap>Blocks left in the original</Cap>
          <Card>
            {sample.left.map((block, i) => (
              <Row key={block.where} label={block.where} sub={block.why} first={i === 0} minHeight={60} chevron onPress={open} />
            ))}
          </Card>
          <Cap>To make it fit</Cap>
          <Card>
            {sample.fitted.map((change, i) => (
              <Row key={change.label} label={change.label} end={change.end} first={i === 0} />
            ))}
          </Card>
        </>
      ) : (
        <>
          <View style={styles.rule} />
          <Text style={text.lead}>No report for this translation.</Text>
          <Sub>
            A report lists the blocks left in the original and what was changed to make the rest fit. Translating is not
            built yet, so there is nothing to report.
          </Sub>
        </>
      )}
      {notice}
    </Screen>
  );
}

function Figure({ value, label, color = colors.ink }: { value: string; label: string; color?: string }) {
  return (
    <View style={styles.figure}>
      <Text style={[styles.figureValue, { color }]}>{value}</Text>
      <Sub style={{ marginTop: 4 }}>{label}</Sub>
    </View>
  );
}

const styles = StyleSheet.create({
  rule: { height: StyleSheet.hairlineWidth, backgroundColor: colors.line2, marginTop: 12, marginBottom: 4 },
  summary: { paddingTop: 14, paddingHorizontal: 16, paddingBottom: 16, gap: 14 },
  title: { fontFamily: fonts.semibold, fontSize: 16, lineHeight: 22, color: colors.ink },
  figures: { flexDirection: 'row', gap: 12 },
  figure: { flex: 1, minWidth: 0 },
  figureValue: { fontFamily: fonts.serif, fontSize: 30, lineHeight: 34 },
  aside: { marginHorizontal: 2 },
  actions: { flexDirection: 'row', gap: 10 },
  action: { flex: 1 },
});
