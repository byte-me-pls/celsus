import { Pressable, StyleSheet, Text, View } from 'react-native';

import { notesIn, plural, shortTitle, statusOf } from '../components/BookInfo';
import type { Book } from '../library';
import { useNav } from '../nav';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Card, Primary, Row, Screen, Secondary, text } from '../ui';

/** The lecture notes kept in one folder, oldest first. */
export function Folder({ folder }: { folder: string }) {
  const nav = useNav();
  const store = useStore();
  const notes = notesIn(store.books, folder);

  const pages = notes.reduce((sum, n) => sum + n.pages, 0);
  const written = new Set(notes.map((n) => n.language).filter(Boolean));
  const about = [plural(notes.length, 'note', 'notes'), plural(pages, 'page', 'pages')];
  if (written.size === 1) about.push(`${[...written][0]} original`);

  // A PDF added from here is a note of this folder, not a book on the shelf.
  const add = async () => {
    const book = await store.addPdf();
    if (book) store.update(book.id, { kind: 'note', folder });
  };

  return (
    <Screen
      title={folder}
      subtitle={about.join(' · ')}
      footer={
        <View style={styles.actions}>
          <Secondary label="Add PDF" onPress={() => void add()} style={styles.action} />
          <Primary label="Capture page" onPress={() => nav.push({ name: 'camera' })} style={[styles.action, styles.capture]} />
        </View>
      }
    >
      {store.problem !== null && (
        <Pressable onPress={store.clearProblem} accessibilityRole="button" accessibilityHint="Dismisses this message" style={styles.problem}>
          <Text style={styles.problemText}>{store.problem}</Text>
        </Pressable>
      )}
      {notes.length === 0 ? (
        <View style={styles.empty}>
          <View style={styles.rule} />
          <Text style={text.lead}>No notes in this folder</Text>
          <Text style={[text.soft, styles.emptyText]}>Add a PDF and it is kept here, with the other notes of {folder}.</Text>
        </View>
      ) : (
        <Card>
          {notes.map((note, i) => (
            <Row
              key={note.id}
              first={i === 0}
              minHeight={56}
              label={shortTitle(note)}
              sub={plural(note.pages, 'page', 'pages')}
              onPress={() => nav.push({ name: 'reader', bookId: note.id })}
              right={<Status note={note} onTranslate={() => nav.push({ name: 'translate', bookId: note.id })} />}
            />
          ))}
        </Card>
      )}
    </Screen>
  );
}

/** At the end of a row: the language a note can be read in, or the way to have it translated. */
function Status({ note, onTranslate }: { note: Book; onTranslate: () => void }) {
  const status = statusOf(note);
  if (status.done) return <Text style={[styles.status, { color: status.color }]}>{status.label}</Text>;
  const started = note.translations.length > 0;
  return (
    <Pressable
      onPress={onTranslate}
      hitSlop={{ top: 8, bottom: 8, left: 8, right: 4 }}
      accessibilityRole="button"
      accessibilityLabel={started ? `${shortTitle(note)}, ${status.label} translated. Translate` : `Translate ${shortTitle(note)}`}
      style={({ pressed }) => [styles.translate, pressed && styles.pressed]}
    >
      <Text style={[styles.status, { color: started ? status.color : colors.ink }]}>{started ? status.label : 'Translate'}</Text>
    </Pressable>
  );
}

const styles = StyleSheet.create({
  actions: { flexDirection: 'row', gap: 10 },
  action: { flex: 1 },
  capture: { height: 50 },
  status: { fontFamily: fonts.medium, fontSize: 13 },
  translate: { height: 32, paddingHorizontal: 12, borderRadius: 16, borderWidth: 1, borderColor: colors.line2, justifyContent: 'center' },
  pressed: { opacity: 0.6 },
  problem: { minHeight: 44, justifyContent: 'center', paddingHorizontal: 2 },
  problemText: { fontFamily: fonts.sans, fontSize: 13, lineHeight: 20, color: colors.ember },
  empty: { paddingHorizontal: 4, paddingTop: 48 },
  rule: { height: 1, backgroundColor: colors.line2, marginBottom: 28 },
  emptyText: { marginTop: 8, fontSize: 15, lineHeight: 22 },
});
