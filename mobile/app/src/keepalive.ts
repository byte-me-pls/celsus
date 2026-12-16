/**
 * Keeps a translation going while the app is in the background. On Android the system stops an app it cannot
 * see after a while; a foreground service, shown as a notification, keeps it. Elsewhere this does nothing.
 */
import { Platform } from 'react-native';
import { requireOptionalNativeModule } from 'expo-modules-core';

type Native = {
  start(title: string, text: string): void;
  stop(): void;
};

const native = Platform.OS === 'android' ? requireOptionalNativeModule<Native>('CelsusKeepAlive') : null;

/** Show (or update) the notification and keep the app running. */
export function keepGoing(title: string, text: string): void {
  try {
    native?.start(title, text);
  } catch {
    // Without the service a translation still runs while the app is open.
  }
}

/** Let the app be stopped again. */
export function letGo(): void {
  try {
    native?.stop();
  } catch {
    // Nothing was kept.
  }
}
