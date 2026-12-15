import { StatusBar } from 'expo-status-bar';
import { useFonts } from 'expo-font';
import { DMSans_400Regular } from '@expo-google-fonts/dm-sans/400Regular';
import { DMSans_500Medium } from '@expo-google-fonts/dm-sans/500Medium';
import { DMSans_600SemiBold } from '@expo-google-fonts/dm-sans/600SemiBold';
import { InstrumentSerif_400Regular } from '@expo-google-fonts/instrument-serif/400Regular';
import { useState } from 'react';
import { View } from 'react-native';
import { SafeAreaProvider } from 'react-native-safe-area-context';

import { TabBar, type Tab } from './src/components/TabBar';
import { engineVersion } from './src/engine';
import { Library } from './src/screens/Library';
import { Soon } from './src/screens/Soon';
import { colors } from './src/theme';

export default function App() {
  const [ready] = useFonts({ DMSans_400Regular, DMSans_500Medium, DMSans_600SemiBold, InstrumentSerif_400Regular });
  const [tab, setTab] = useState<Tab>('library');
  const [sheetOpen, setSheetOpen] = useState(false);
  return (
    <SafeAreaProvider>
      <StatusBar style="light" />
      {!ready ? (
        <View style={{ flex: 1, backgroundColor: colors.black }} />
      ) : (
        <View style={{ flex: 1, backgroundColor: colors.black }}>
          {/* The library stays mounted, so coming back to it finds the shelf as it was left. */}
          <View style={{ flex: 1, display: tab === 'library' ? 'flex' : 'none' }}>
            <Library onSheet={setSheetOpen} />
          </View>
          {tab === 'translations' && (
            <Soon
              heading="Translations"
              title="No translations yet"
              text="Translations that are running or waiting will be listed here. Translating is not built yet."
            />
          )}
          {tab === 'account' && (
            <Soon
              heading="Account"
              title="Not signed in"
              text="Your plan, the pages you have left and your own API key will live here. Signing in is not built yet."
              note={`Engine ${engineVersion()}`}
            />
          )}
          {tab === 'camera' && (
            <Soon
              heading="Capture"
              title="Photograph a page"
              text="Point the camera at a page and get it back straightened and translated. This is not built yet."
            />
          )}
          <TabBar current={tab} onChange={setTab} hidden={tab === 'library' && sheetOpen} />
        </View>
      )}
    </SafeAreaProvider>
  );
}
