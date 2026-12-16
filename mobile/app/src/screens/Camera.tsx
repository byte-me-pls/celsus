import { File, Directory, Paths } from 'expo-file-system';
import * as ImagePicker from 'expo-image-picker';
import { type ReactNode, useRef, useState } from 'react';
import { ActivityIndicator, Image, Linking, Pressable, ScrollView, StyleSheet, Text, View } from 'react-native';
import { CameraView, useCameraPermissions } from 'expo-camera';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { Icon } from '../components/Icon';
import { photosToPdf, straightenPhoto } from '../engine';
import { languageName } from '../languages';
import { explain } from '../library';
import { useNav } from '../nav';
import { useReadingModels } from '../reading';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Primary, Secondary, Segmented, text, useNotBuilt } from '../ui';

type Mode = 'one' | 'many';

/** A photographed page, straightened. */
type Shot = { uri: string; path: string; width: number; height: number; found: boolean };

const plain = (uri: string) => decodeURIComponent(uri.replace(/^file:\/\//, ''));

/** Where the pages being photographed are kept until they go on the shelf. */
function shots(): Directory {
  const dir = new Directory(Paths.cache, 'capture');
  if (!dir.exists) dir.create({ intermediates: true, idempotent: true });
  return dir;
}

/** The photo at `uri` with the page found in it, cut out and made flat. */
function straighten(uri: string): Shot {
  const file = new File(shots(), `${Date.now().toString(36)}${Math.floor(Math.random() * 1e4)}.jpg`);
  const made = straightenPhoto(plain(uri), plain(file.uri));
  return { uri: file.uri, path: plain(file.uri), width: made.width, height: made.height, found: made.found };
}

/** Photographing pages of paper: one, or several in a row, then onto the shelf to be translated. */
export function Camera() {
  const insets = useSafeAreaInsets();
  const nav = useNav();
  const { settings, addMade } = useStore();
  const reader = useReadingModels();
  const { notice, tell } = useNotBuilt();
  const [permission, ask] = useCameraPermissions();
  const camera = useRef<CameraView>(null);
  const [ready, setReady] = useState(false);
  const [torch, setTorch] = useState(false);
  const [busy, setBusy] = useState(false);
  const [mode, setMode] = useState<Mode>('one');
  const [pages, setPages] = useState<Shot[]>([]);
  const [shown, setShown] = useState(0);
  const [reviewing, setReviewing] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);

  const target = languageName(settings.target);

  const took = (uri: string) => {
    const shot = straighten(uri);
    // The photo as taken is not kept: the straightened page is what goes on.
    try {
      new File(uri).delete();
    } catch {
      // A photo chosen from the gallery is not ours to delete.
    }
    setPages((now) => {
      setShown(now.length);
      return [...now, shot];
    });
    if (mode === 'one') {
      setTorch(false);
      setReady(false); // the viewfinder is taken down while the page is shown
      setReviewing(true);
    }
  };

  const shoot = async () => {
    if (!ready || busy) return;
    setBusy(true);
    try {
      const picture = await camera.current?.takePictureAsync({ quality: 0.92 });
      if (picture) took(picture.uri);
    } catch (error) {
      tell(`The photo could not be taken. ${explain(error)}`);
    } finally {
      setBusy(false);
    }
  };

  const choose = async () => {
    if (busy) return;
    setBusy(true);
    try {
      const result = await ImagePicker.launchImageLibraryAsync({
        mediaTypes: ['images'],
        allowsMultipleSelection: mode === 'many',
        quality: 1,
      });
      if (!result.canceled) {
        for (const asset of result.assets) took(asset.uri);
        setTorch(false);
        setReady(false);
        setReviewing(true);
      }
    } catch (error) {
      tell(`That photo could not be opened. ${explain(error)}`);
    } finally {
      setBusy(false);
    }
  };

  const retake = () => {
    const gone = pages[shown];
    if (gone) {
      try {
        new File(gone.uri).delete();
      } catch {
        // Already gone.
      }
    }
    const rest = pages.filter((_, i) => i !== shown);
    setPages(rest);
    setShown(Math.max(0, rest.length - 1));
    setReviewing(false);
  };

  /** Lay the pages in a PDF and put it on the shelf; then translate it, if asked. */
  const keep = (translate: boolean) => {
    if (busy || pages.length === 0) return;
    setBusy(true);
    try {
      const when = new Date();
      const name = `${pages.length === 1 ? 'Photographed page' : 'Photographed pages'} ${when.toLocaleDateString('en-GB', { day: 'numeric', month: 'short' })} ${when.toTimeString().slice(0, 5)}.pdf`;
      const pdf = new File(shots(), `pages-${Date.now().toString(36)}.pdf`);
      photosToPdf(
        pages.map((p) => p.path),
        plain(pdf.uri),
      );
      const book = addMade(pdf.uri, name);
      try {
        pdf.delete();
        for (const p of pages) new File(p.uri).delete();
      } catch {
        // The cache is emptied by the system in time.
      }
      if (!book) {
        tell('The pages could not be put on the shelf.');
        return;
      }
      setPages([]);
      nav.replace(translate ? { name: 'translate', bookId: book.id } : { name: 'reader', bookId: book.id });
    } catch (error) {
      tell(`The pages could not be put together. ${explain(error)}`);
    } finally {
      setBusy(false);
    }
  };

  const frame = (title: string, children: ReactNode) => (
    <View style={[styles.screen, { paddingTop: insets.top + 6, paddingBottom: insets.bottom + 16 }]}>
      <View style={styles.top}>
        <Pressable onPress={nav.back} accessibilityRole="button" accessibilityLabel="Close" style={styles.close}>
          <Icon name="close" color={colors.ink} size={20} />
        </Pressable>
        <Text style={styles.title} accessibilityRole="header" numberOfLines={1}>
          {title}
        </Text>
        <View style={styles.pill}>
          <Text style={styles.pillText} numberOfLines={1}>
            To {target}
          </Text>
        </View>
      </View>
      {children}
      {notice}
    </View>
  );

  if (reviewing && pages.length > 0) {
    const page = pages[Math.min(shown, pages.length - 1)];
    return frame(
      pages.length === 1 ? 'Your page' : `Your pages · ${pages.length}`,
      <>
        <View style={styles.finder}>
          <Image source={{ uri: page.uri }} resizeMode="contain" style={StyleSheet.absoluteFill} accessibilityLabel={`Page ${shown + 1}, straightened`} />
          <View style={styles.statusBand}>
            <Text style={styles.status}>
              {page.found
                ? 'Straightened. The edges of the page were found and the rest cut away.'
                : 'The edges of the page were not found, so the photo is kept whole. Retake it on a darker surface to straighten it.'}
            </Text>
          </View>
          {busy && (
            <View style={styles.busy}>
              <ActivityIndicator color={colors.ember} />
            </View>
          )}
        </View>
        <View style={styles.resultControls}>
          {pages.length > 1 && (
            <ScrollView horizontal style={styles.strip} contentContainerStyle={styles.stripInner} showsHorizontalScrollIndicator={false}>
              {pages.map((p, i) => (
                <Pressable key={p.uri} onPress={() => setShown(i)} accessibilityRole="button" accessibilityLabel={`Page ${i + 1}`}>
                  <View style={[styles.thumb, i === shown && styles.thumbOn]}>
                    <Image source={{ uri: p.uri }} style={StyleSheet.absoluteFill} resizeMode="cover" />
                  </View>
                </Pressable>
              ))}
            </ScrollView>
          )}
          {!reader.ready && (
            <Pressable onPress={() => nav.push({ name: 'scans' })} accessibilityRole="button">
              <Text style={[text.soft, { color: '#fab219' }]}>
                To translate a photographed page, the scan reader must be on this phone first. Tap to download it.
              </Text>
            </Pressable>
          )}
          <View style={styles.pair}>
            <Pressable onPress={retake} accessibilityRole="button" style={({ pressed }) => [styles.retake, pressed && styles.pressed]}>
              <Text style={styles.retakeText}>Retake</Text>
            </Pressable>
            <Pressable
              onPress={() => {
                setMode('many');
                setReviewing(false);
              }}
              accessibilityRole="button"
              style={({ pressed }) => [styles.retake, pressed && styles.pressed]}
            >
              <Text style={styles.retakeText}>Add page</Text>
            </Pressable>
          </View>
          <View style={styles.pair}>
            <Secondary label="Save to shelf" onPress={() => keep(false)} disabled={busy} style={{ flex: 1 }} />
            <Primary label="Translate" onPress={() => keep(true)} disabled={busy || !reader.ready} style={{ flex: 1 }} />
          </View>
          <Text style={styles.foot}>The pages stay on your phone</Text>
        </View>
      </>,
    );
  }

  // Still finding out whether the camera may be used: draw the frame and nothing in it.
  if (!permission) return frame('Capture page', <View style={styles.finder} />);

  if (!permission.granted) {
    const refused = !permission.canAskAgain;
    return frame(
      'Capture page',
      <View style={styles.asking}>
        <View style={styles.rule} />
        <Text style={text.lead}>{refused ? 'The camera is switched off for Celsus.' : 'Celsus needs the camera to photograph a page.'}</Text>
        <Text style={text.soft}>
          {refused
            ? 'Without it no page can be photographed. You can allow the camera in the settings of your phone, choose a photo you have, or go back.'
            : 'It is used only while this screen is open. The photo stays on your phone.'}
        </Text>
        <View style={styles.askingButtons}>
          {refused ? (
            <Primary label="Open settings" onPress={() => void Linking.openSettings()} />
          ) : (
            <Primary label="Allow the camera" onPress={() => void ask()} />
          )}
          <Secondary label="Choose a photo" onPress={() => void choose()} />
          <Secondary label="Back" onPress={nav.back} />
        </View>
      </View>,
    );
  }

  return frame(
    'Capture page',
    <>
      <View style={styles.finder}>
        <CameraView
          ref={camera}
          style={StyleSheet.absoluteFill}
          facing="back"
          enableTorch={torch}
          onCameraReady={() => setReady(true)}
          onMountError={(event) => setFailed(event.message)}
        />
        {failed !== null ? (
          <View style={styles.failed}>
            <Text style={styles.status}>The camera could not start. {failed}</Text>
          </View>
        ) : (
          <>
            {/* A guide for holding the phone. The page is found in the photo afterwards, wherever it lies. */}
            <View pointerEvents="none" style={styles.guideArea}>
              <View style={styles.guide}>
                <View style={[styles.dot, { left: -7, top: -7 }]} />
                <View style={[styles.dot, { right: -7, top: -7 }]} />
                <View style={[styles.dot, { left: -7, bottom: -7 }]} />
                <View style={[styles.dot, { right: -7, bottom: -7 }]} />
              </View>
            </View>
            {mode === 'many' && pages.length > 0 && (
              <View pointerEvents="none" style={styles.count}>
                <Text style={styles.pillText}>
                  {pages.length} {pages.length === 1 ? 'page' : 'pages'}
                </Text>
              </View>
            )}
            <View pointerEvents="none" style={styles.statusBand}>
              <Text style={styles.status}>Lay the page on a darker surface, all of it in sight</Text>
            </View>
            {busy && (
              <View style={styles.busy}>
                <ActivityIndicator color={colors.ember} />
              </View>
            )}
          </>
        )}
      </View>
      <View style={styles.controls}>
        <Segmented<Mode>
          label="Capture mode"
          options={[
            { value: 'one', label: 'Single page' },
            { value: 'many', label: 'Several pages' },
          ]}
          value={mode}
          onChange={setMode}
        />
        <View style={styles.shutterRow}>
          <Pressable
            onPress={() => void choose()}
            accessibilityRole="button"
            accessibilityLabel="Choose from photos"
            style={({ pressed }) => [styles.side, pressed && styles.pressed]}
          >
            <Icon name="image" color={colors.ink} size={22} weight={1.7} />
          </Pressable>
          <Pressable
            onPress={() => void shoot()}
            disabled={!ready || busy}
            accessibilityRole="button"
            accessibilityLabel="Capture the page"
            accessibilityState={{ disabled: !ready || busy }}
            style={({ pressed }) => [styles.shutter, (pressed || !ready || busy) && styles.pressed]}
          >
            <View style={styles.shutterCore} />
          </Pressable>
          {mode === 'many' && pages.length > 0 ? (
            <Pressable
              onPress={() => {
                setTorch(false);
                setReady(false);
                setShown(pages.length - 1);
                setReviewing(true);
              }}
              accessibilityRole="button"
              accessibilityLabel={`Done, ${pages.length} pages`}
              style={({ pressed }) => [styles.done, pressed && styles.pressed]}
            >
              <Text style={styles.doneText}>Done</Text>
            </Pressable>
          ) : (
            <Pressable
              onPress={() => setTorch((on) => !on)}
              accessibilityRole="switch"
              accessibilityLabel="Light"
              accessibilityState={{ checked: torch }}
              style={({ pressed }) => [styles.side, torch && styles.sideOn, pressed && styles.pressed]}
            >
              <Icon name="flash" color={torch ? colors.onEmber : colors.ink} size={22} weight={1.7} />
            </Pressable>
          )}
        </View>
      </View>
    </>,
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: colors.black },
  top: { flexDirection: 'row', alignItems: 'center', gap: 4, paddingHorizontal: 12 },
  close: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' },
  title: { flex: 1, fontFamily: fonts.serif, fontSize: 26, lineHeight: 44, color: colors.ink },
  pill: {
    height: 32,
    paddingHorizontal: 12,
    borderWidth: 1,
    borderColor: colors.line2,
    borderRadius: 16,
    justifyContent: 'center',
  },
  pillText: { fontFamily: fonts.medium, fontSize: 13, color: colors.ink2 },

  // Takes whatever height the controls leave, so it fits short and tall phones alike.
  finder: {
    flex: 1,
    marginTop: 12,
    marginHorizontal: 12,
    borderRadius: 20,
    overflow: 'hidden',
    backgroundColor: '#1a1512',
  },
  guideArea: { position: 'absolute', left: 0, right: 0, top: 0, bottom: 0, paddingHorizontal: 44, paddingTop: 40, paddingBottom: 60 },
  guide: { flex: 1, borderWidth: 2, borderColor: colors.ember, borderRadius: 2 },
  dot: {
    position: 'absolute',
    width: 14,
    height: 14,
    borderRadius: 7,
    borderWidth: 2,
    borderColor: colors.ember,
    backgroundColor: colors.ink,
  },
  statusBand: { position: 'absolute', left: 0, right: 0, bottom: 0, padding: 14, backgroundColor: 'rgba(0,0,0,0.45)' },
  status: { textAlign: 'center', fontFamily: fonts.medium, fontSize: 13, lineHeight: 20, color: colors.ink },
  failed: { position: 'absolute', left: 0, right: 0, top: 0, bottom: 0, padding: 24, justifyContent: 'center', backgroundColor: '#1a1512' },

  controls: { paddingTop: 16, paddingHorizontal: 16, gap: 16 },
  shutterRow: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between', paddingHorizontal: 12 },
  side: {
    width: 52,
    height: 52,
    borderWidth: 1,
    borderColor: colors.line2,
    borderRadius: 14,
    backgroundColor: colors.raised,
    alignItems: 'center',
    justifyContent: 'center',
  },
  sideOn: { backgroundColor: colors.ember, borderColor: colors.ember },
  shutter: {
    width: 76,
    height: 76,
    borderRadius: 38,
    borderWidth: 3,
    borderColor: colors.ink,
    alignItems: 'center',
    justifyContent: 'center',
  },
  shutterCore: { width: 60, height: 60, borderRadius: 30, backgroundColor: colors.ember },

  resultControls: { paddingTop: 16, paddingHorizontal: 16, gap: 12 },
  pair: { flexDirection: 'row', gap: 10 },
  retake: {
    flex: 1,
    height: 50,
    borderWidth: 1,
    borderColor: colors.line2,
    borderRadius: 13,
    alignItems: 'center',
    justifyContent: 'center',
  },
  retakeText: { fontFamily: fonts.medium, fontSize: 15, color: colors.ink },
  keep: { flex: 1, height: 50, borderRadius: 13, backgroundColor: colors.ember, alignItems: 'center', justifyContent: 'center' },
  keepText: { fontFamily: fonts.semibold, fontSize: 15, color: colors.onEmber },
  foot: { textAlign: 'center', fontFamily: fonts.sans, fontSize: 13, lineHeight: 20, color: colors.soft },

  asking: { flex: 1, paddingHorizontal: 20, paddingTop: 28, gap: 12 },
  rule: { height: 1, backgroundColor: colors.line2, marginBottom: 8 },
  askingButtons: { marginTop: 'auto', gap: 10 },
  pressed: { opacity: 0.6 },
  count: {
    position: 'absolute',
    top: 12,
    alignSelf: 'center',
    paddingHorizontal: 12,
    paddingVertical: 6,
    borderRadius: 14,
    backgroundColor: 'rgba(0,0,0,0.6)',
  },
  strip: { flexGrow: 0 },
  stripInner: { gap: 8, paddingHorizontal: 2 },
  thumb: { width: 54, height: 72, borderRadius: 4, borderWidth: 2, borderColor: 'transparent', overflow: 'hidden' },
  thumbOn: { borderColor: colors.ember },
  busy: { position: 'absolute', left: 0, right: 0, top: 0, bottom: 0, alignItems: 'center', justifyContent: 'center', backgroundColor: 'rgba(0,0,0,0.5)' },
  done: {
    height: 52,
    minWidth: 52,
    paddingHorizontal: 14,
    borderRadius: 26,
    backgroundColor: colors.ember,
    alignItems: 'center',
    justifyContent: 'center',
  },
  doneText: { fontFamily: fonts.semibold, fontSize: 15, color: colors.onEmber },
});
