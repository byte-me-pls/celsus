import { type ReactNode, useRef, useState } from 'react';
import { Image, Linking, Pressable, StyleSheet, Text, View } from 'react-native';
import { CameraView, useCameraPermissions } from 'expo-camera';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { Icon } from '../components/Icon';
import { languageName } from '../languages';
import { useNav } from '../nav';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Primary, Secondary, Segmented, text, useNotBuilt } from '../ui';

type Mode = 'one' | 'many';
type Side = 'target' | 'original';

/** Photographing a page of paper. The viewfinder, the torch and the shutter work; what follows does not yet. */
export function Camera() {
  const insets = useSafeAreaInsets();
  const nav = useNav();
  const { settings } = useStore();
  const { notice, say, tell } = useNotBuilt();
  const [permission, ask] = useCameraPermissions();
  const camera = useRef<CameraView>(null);
  const [ready, setReady] = useState(false);
  const [torch, setTorch] = useState(false);
  const [taking, setTaking] = useState(false);
  const [photo, setPhoto] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);

  const target = languageName(settings.target);

  const shoot = async () => {
    if (!ready || taking) return;
    setTaking(true);
    try {
      const picture = await camera.current?.takePictureAsync({ quality: 0.9 });
      if (picture) {
        setTorch(false);
        setReady(false); // the viewfinder is taken down while the photo is shown
        setPhoto(picture.uri);
      }
    } catch {
      tell('The photo could not be taken. Try again.');
    } finally {
      setTaking(false);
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
            ? 'Without it no page can be photographed. You can allow the camera in the settings of your phone, or go back.'
            : 'It is used only while this screen is open. The photo stays on your phone.'}
        </Text>
        <View style={styles.askingButtons}>
          {refused ? (
            <Primary label="Open settings" onPress={() => void Linking.openSettings()} />
          ) : (
            <Primary label="Allow the camera" onPress={() => void ask()} />
          )}
          <Secondary label="Back" onPress={nav.back} />
        </View>
      </View>,
    );
  }

  if (photo !== null) {
    return frame(
      'Photo taken',
      <>
        <View style={styles.finder}>
          <Image source={{ uri: photo }} resizeMode="contain" style={StyleSheet.absoluteFill} accessibilityLabel="The photo you took" />
          <View style={styles.statusBand}>
            <Text style={styles.status}>Straightening and translating a photographed page are not built yet.</Text>
          </View>
        </View>
        <View style={styles.resultControls}>
          <Segmented<Side>
            label="Language"
            options={[
              { value: 'target', label: target },
              { value: 'original', label: 'Original' },
            ]}
            value="original"
            // Only the photo as taken exists, so the choice stays on it.
            onChange={(side) => side === 'target' && say('Translating a photographed page')}
          />
          <View style={styles.pair}>
            <Pressable
              onPress={() => setPhoto(null)}
              accessibilityRole="button"
              style={({ pressed }) => [styles.retake, pressed && styles.pressed]}
            >
              <Text style={styles.retakeText}>Retake</Text>
            </Pressable>
            <Pressable
              onPress={() => say('Saving a photographed page to the shelf')}
              accessibilityRole="button"
              style={({ pressed }) => [styles.keep, pressed && styles.pressed]}
            >
              <Text style={styles.keepText}>Save to shelf</Text>
            </Pressable>
          </View>
          <Text style={styles.foot}>The photo stays on your phone</Text>
        </View>
      </>,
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
            {/* A fixed guide for holding the phone. Nothing is detected: the app does not look for the page. */}
            <View pointerEvents="none" style={styles.guideArea}>
              <View style={styles.guide}>
                <View style={[styles.dot, { left: -7, top: -7 }]} />
                <View style={[styles.dot, { right: -7, top: -7 }]} />
                <View style={[styles.dot, { left: -7, bottom: -7 }]} />
                <View style={[styles.dot, { right: -7, bottom: -7 }]} />
              </View>
            </View>
            <View pointerEvents="none" style={styles.statusBand}>
              <Text style={styles.status}>Fit the page inside the frame</Text>
            </View>
          </>
        )}
      </View>
      <View style={styles.controls}>
        <Segmented<Mode>
          label="Capture mode"
          options={[
            { value: 'one', label: 'Single page' },
            { value: 'many', label: 'Batch (lecture notes)' },
          ]}
          value="one"
          onChange={(mode) => mode === 'many' && say('Capturing several pages in a batch')}
        />
        <View style={styles.shutterRow}>
          <Pressable
            onPress={() => say('Choosing from your photos')}
            accessibilityRole="button"
            accessibilityLabel="Choose from photos"
            style={({ pressed }) => [styles.side, pressed && styles.pressed]}
          >
            <Icon name="image" color={colors.ink} size={22} weight={1.7} />
          </Pressable>
          <Pressable
            onPress={() => void shoot()}
            disabled={!ready || taking}
            accessibilityRole="button"
            accessibilityLabel="Capture the page"
            accessibilityState={{ disabled: !ready || taking }}
            style={({ pressed }) => [styles.shutter, (pressed || !ready || taking) && styles.pressed]}
          >
            <View style={styles.shutterCore} />
          </Pressable>
          <Pressable
            onPress={() => setTorch((on) => !on)}
            accessibilityRole="switch"
            accessibilityLabel="Light"
            accessibilityState={{ checked: torch }}
            style={({ pressed }) => [styles.side, torch && styles.sideOn, pressed && styles.pressed]}
          >
            <Icon name="flash" color={torch ? colors.onEmber : colors.ink} size={22} weight={1.7} />
          </Pressable>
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
});
