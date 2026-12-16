import { type ReactNode, createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import { BackHandler } from 'react-native';

/** Every place in the app. The three tabs are where a stack starts; the rest are pushed on top. */
export type Route =
  | { name: 'library' }
  | { name: 'translations' }
  | { name: 'account' }
  | { name: 'welcome' }
  | { name: 'camera' }
  | { name: 'search' }
  | { name: 'folder'; folder: string }
  | { name: 'reader'; bookId: string }
  | { name: 'readerSettings' }
  | { name: 'scans' }
  | { name: 'translate'; bookId: string }
  | { name: 'report'; jobId: string }
  | { name: 'plans' }
  | { name: 'languages' }
  | { name: 'key' }
  | { name: 'signIn' };

export type TabName = 'library' | 'translations' | 'account';

type Nav = {
  route: Route;
  /** The tab the current stack stands on. */
  tab: TabName;
  /** True when something is pushed on top of the tab. */
  deep: boolean;
  push: (route: Route) => void;
  /** Swap the top of the stack, so that Back skips the screen being left. */
  replace: (route: Route) => void;
  back: () => void;
  /** Go to a tab, dropping whatever was pushed. */
  go: (tab: TabName) => void;
  /** A tab's screen can ask the tab bar to step aside, as the library does while a book's sheet is up. */
  barHidden: boolean;
  hideBar: (hidden: boolean) => void;
};

const Context = createContext<Nav | null>(null);

export function NavProvider({ first, children }: { first: Route[]; children: ReactNode }) {
  const [stack, setStack] = useState<Route[]>(first);
  const [barHidden, hideBar] = useState(false);

  const push = useCallback((route: Route) => setStack((s) => [...s, route]), []);
  const replace = useCallback((route: Route) => setStack((s) => [...s.slice(0, -1), route]), []);
  const back = useCallback(() => setStack((s) => (s.length > 1 ? s.slice(0, -1) : s)), []);
  const go = useCallback((tab: TabName) => setStack([{ name: tab }]), []);

  useEffect(() => {
    const sub = BackHandler.addEventListener('hardwareBackPress', () => {
      if (stack.length > 1) {
        back();
        return true;
      }
      if (stack[0].name !== 'library') {
        go('library');
        return true;
      }
      return false; // leave the app
    });
    return () => sub.remove();
  }, [stack, back, go]);

  const nav = useMemo<Nav>(() => {
    const root = stack[0].name;
    const tab: TabName = root === 'translations' || root === 'account' ? root : 'library';
    return { route: stack[stack.length - 1], tab, deep: stack.length > 1, push, replace, back, go, barHidden, hideBar };
  }, [stack, push, replace, back, go, barHidden]);

  return <Context.Provider value={nav}>{children}</Context.Provider>;
}

export function useNav(): Nav {
  const nav = useContext(Context);
  if (!nav) throw new Error('useNav outside NavProvider');
  return nav;
}
