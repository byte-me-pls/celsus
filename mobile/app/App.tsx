import { StatusBar } from 'expo-status-bar';
import { useFonts } from 'expo-font';
import { DMSans_400Regular } from '@expo-google-fonts/dm-sans/400Regular';
import { DMSans_500Medium } from '@expo-google-fonts/dm-sans/500Medium';
import { DMSans_600SemiBold } from '@expo-google-fonts/dm-sans/600SemiBold';
import { InstrumentSerif_400Regular } from '@expo-google-fonts/instrument-serif/400Regular';
import { InstrumentSerif_400Regular_Italic } from '@expo-google-fonts/instrument-serif/400Regular_Italic';
import { View } from 'react-native';
import { SafeAreaProvider } from 'react-native-safe-area-context';

import { TabBar } from './src/components/TabBar';
import { NavProvider, type Route, useNav } from './src/nav';
import { Account } from './src/screens/Account';
import { Camera } from './src/screens/Camera';
import { Folder } from './src/screens/Folder';
import { Key } from './src/screens/Key';
import { Languages } from './src/screens/Languages';
import { Library } from './src/screens/Library';
import { Plans } from './src/screens/Plans';
import { Queue } from './src/screens/Queue';
import { Reader } from './src/screens/Reader';
import { ReaderSettings } from './src/screens/ReaderSettings';
import { Scans } from './src/screens/Scans';
import { Report } from './src/screens/Report';
import { Search } from './src/screens/Search';
import { SignIn } from './src/screens/SignIn';
import { Translate } from './src/screens/Translate';
import { Welcome } from './src/screens/Welcome';
import { StoreProvider, useStore } from './src/store';
import { colors } from './src/theme';

function Shown({ route }: { route: Route }) {
  switch (route.name) {
    case 'library':
      return <Library />;
    case 'translations':
      return <Queue />;
    case 'account':
      return <Account />;
    case 'welcome':
      return <Welcome />;
    case 'camera':
      return <Camera />;
    case 'search':
      return <Search />;
    case 'folder':
      return <Folder folder={route.folder} />;
    case 'reader':
      return <Reader bookId={route.bookId} />;
    case 'readerSettings':
      return <ReaderSettings />;
    case 'scans':
      return <Scans />;
    case 'translate':
      return <Translate bookId={route.bookId} />;
    case 'report':
      return <Report jobId={route.jobId} />;
    case 'plans':
      return <Plans />;
    case 'languages':
      return <Languages />;
    case 'key':
      return <Key />;
    case 'signIn':
      return <SignIn />;
  }
}

function Screens() {
  const nav = useNav();
  return (
    <View style={{ flex: 1, backgroundColor: colors.black }}>
      <Shown route={nav.route} />
      <TabBar />
    </View>
  );
}

/** Starts on the welcome screen the first time, on the library after that. */
function Start() {
  const { settings } = useStore();
  const first: Route[] = settings.welcomed ? [{ name: 'library' }] : [{ name: 'library' }, { name: 'welcome' }];
  return (
    <NavProvider first={first}>
      <Screens />
    </NavProvider>
  );
}

export default function App() {
  const [ready] = useFonts({
    DMSans_400Regular,
    DMSans_500Medium,
    DMSans_600SemiBold,
    InstrumentSerif_400Regular,
    InstrumentSerif_400Regular_Italic,
  });
  return (
    <SafeAreaProvider>
      <StatusBar style="light" />
      {ready ? (
        <StoreProvider>
          <Start />
        </StoreProvider>
      ) : (
        <View style={{ flex: 1, backgroundColor: colors.black }} />
      )}
    </SafeAreaProvider>
  );
}
