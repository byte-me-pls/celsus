import { StyleSheet, View } from 'react-native';

import { cancelReadingModels, fetchReadingModels, readingModelsBytes, useReadingModels } from '../reading';
import { colors } from '../theme';
import { Bar, Card, Primary, Row, Screen, Secondary, Sub } from '../ui';

const amber = '#fab219';
const megabytes = (bytes: number) => `${Math.round(bytes / 1_000_000)} MB`;

/** Scanned pages: fetching the models that read their words, on the phone. */
export function Scans() {
  const { ready, fetching, problem } = useReadingModels();
  const total = readingModelsBytes();
  return (
    <Screen
      title="Scanned pages"
      footer={
        ready ? undefined : fetching ? (
          <Secondary label="Stop downloading" onPress={cancelReadingModels} />
        ) : (
          <Primary label={`Download the reader · ${megabytes(total)}`} onPress={fetchReadingModels} />
        )
      }
    >
      <Card>
        <Row
          first
          minHeight={64}
          label="Scan reader"
          sub={
            ready
              ? 'On this phone. Scanned pages are read before they are translated.'
              : fetching
                ? `Downloading · ${megabytes(fetching.done)} of ${megabytes(fetching.total)}`
                : 'Not downloaded'
          }
          subColor={ready ? colors.done : undefined}
        />
        {fetching && (
          <View style={styles.bar}>
            <Bar percent={fetching.total > 0 ? (fetching.done / fetching.total) * 100 : 0} />
          </View>
        )}
      </Card>
      {!!problem && problem !== 'cancelled' && (
        <Sub style={[styles.aside, { color: amber }]}>The download did not finish. {problem}</Sub>
      )}
      <Sub style={styles.aside}>
        A page that is only a photo or a scan has no text in it to translate. The scan reader finds its words first,
        on this phone, so the page can be translated in place like any other.
      </Sub>
      <Sub style={styles.aside}>
        It is downloaded once, from the PaddleOCR project on Hugging Face, and checked before it is used. Nothing of
        your pages is sent for reading them.
      </Sub>
    </Screen>
  );
}

const styles = StyleSheet.create({
  bar: { paddingHorizontal: 16, paddingBottom: 14 },
  aside: { marginHorizontal: 4, marginTop: 12 },
});
