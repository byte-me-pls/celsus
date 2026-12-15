import { Asset } from 'expo-asset';
import { Directory, File, Paths } from 'expo-file-system';
import { DMSans_400Regular } from '@expo-google-fonts/dm-sans/400Regular';
import { DMSans_600SemiBold } from '@expo-google-fonts/dm-sans/600SemiBold';
import { InstrumentSerif_400Regular } from '@expo-google-fonts/instrument-serif/400Regular';
import { InstrumentSerif_400Regular_Italic } from '@expo-google-fonts/instrument-serif/400Regular_Italic';
import { Platform } from 'react-native';

/** Where the system keeps its fonts; every app may read them. */
export const systemFonts = Platform.OS === 'android' ? ['/system/fonts'] : ['/System/Library/Fonts'];

/** The app's own fonts under the names the engine looks for. */
const spare: [string, number][] = [
  ['sans.ttf', DMSans_400Regular],
  ['sans-bold.ttf', DMSans_600SemiBold],
  ['serif.ttf', InstrumentSerif_400Regular],
  ['serif-italic.ttf', InstrumentSerif_400Regular_Italic],
];

const plain = (uri: string) => decodeURIComponent(uri.replace(/^file:\/\//, ''));

/**
 * A folder with the app's own fonts as plain files, for the engine to write translations in when the system
 * has none it knows. They are copied out of the app the first time. Resolves to null if that fails: the
 * engine then has the system's fonts alone.
 */
export async function spareFonts(): Promise<string | null> {
  try {
    const dir = new Directory(Paths.document, 'fonts');
    if (!dir.exists) dir.create({ intermediates: true });
    for (const [name, module] of spare) {
      const file = new File(dir, name);
      if (file.exists) continue;
      const asset = await Asset.fromModule(module).downloadAsync();
      if (!asset.localUri) return null;
      new File(asset.localUri).copySync(file);
    }
    return plain(dir.uri).replace(/\/$/, '');
  } catch {
    return null;
  }
}
