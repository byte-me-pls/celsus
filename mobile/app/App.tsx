import { StatusBar } from 'expo-status-bar';
import { useFonts } from 'expo-font';
import { DMSans_400Regular } from '@expo-google-fonts/dm-sans/400Regular';
import { DMSans_500Medium } from '@expo-google-fonts/dm-sans/500Medium';
import { DMSans_600SemiBold } from '@expo-google-fonts/dm-sans/600SemiBold';
import { InstrumentSerif_400Regular } from '@expo-google-fonts/instrument-serif/400Regular';
import { View } from 'react-native';
import { SafeAreaProvider } from 'react-native-safe-area-context';

import { Library } from './src/screens/Library';
import { colors } from './src/theme';

export default function App() {
  const [ready] = useFonts({ DMSans_400Regular, DMSans_500Medium, DMSans_600SemiBold, InstrumentSerif_400Regular });
  return (
    <SafeAreaProvider>
      <StatusBar style="light" />
      {ready ? <Library /> : <View style={{ flex: 1, backgroundColor: colors.black }} />}
    </SafeAreaProvider>
  );
}
