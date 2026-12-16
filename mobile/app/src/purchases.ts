import { Linking, Platform } from 'react-native';
import Purchases, { PRODUCT_CATEGORY, type PurchasesStoreProduct } from 'react-native-purchases';

/**
 * Buying pages in the app stores, through RevenueCat. What is bought reaches the reader's allowance at Celsus's
 * service by RevenueCat's webhook (`supabase/functions/purchases`), not from here: the app only starts the
 * purchase, for the reader who is signed in.
 *
 * The app is pointed at RevenueCat at build time with `EXPO_PUBLIC_REVENUECAT_ANDROID_KEY` and
 * `EXPO_PUBLIC_REVENUECAT_IOS_KEY` (its public SDK keys); without one nothing can be bought.
 */

/** The store products. A pack of 1,000 pages, and the monthly plan of 1,000 pages a month. */
export const PACK = 'celsus_pages_1000';
export const PLAN = 'celsus_monthly_1000';

const key = Platform.OS === 'ios' ? process.env.EXPO_PUBLIC_REVENUECAT_IOS_KEY : process.env.EXPO_PUBLIC_REVENUECAT_ANDROID_KEY;

/** Whether this build can sell anything. */
export const sellable = !!key;

let configuredFor: string | null = null;

/** Make RevenueCat know the reader as their id at Celsus's service, which the webhook credits. */
async function as(reader: string) {
  if (!key) throw new Error('Buying is not set up in this build.');
  if (configuredFor === null) {
    Purchases.configure({ apiKey: key, appUserID: reader });
  } else if (configuredFor !== reader) {
    await Purchases.logIn(reader);
  }
  configuredFor = reader;
}

export type Offer = { id: string; price: string; product: PurchasesStoreProduct };

/** What is for sale, with prices as the store shows them to this reader. */
export async function offers(reader: string): Promise<{ pack?: Offer; plan?: Offer }> {
  await as(reader);
  const [packs, plans] = await Promise.all([
    Purchases.getProducts([PACK], PRODUCT_CATEGORY.NON_SUBSCRIPTION),
    Purchases.getProducts([PLAN], PRODUCT_CATEGORY.SUBSCRIPTION),
  ]);
  const offer = (p?: PurchasesStoreProduct) => (p ? { id: p.identifier, price: p.priceString, product: p } : undefined);
  return { pack: offer(packs[0]), plan: offer(plans[0]) };
}

/** Buy `offer` for `reader`. Says whether it went through; throws with why if it failed, not if it was given up. */
export async function buy(reader: string, offer: Offer): Promise<boolean> {
  await as(reader);
  try {
    await Purchases.purchaseStoreProduct(offer.product);
    return true;
  } catch (error) {
    const e = error as { userCancelled?: boolean | null; code?: string };
    if (e.userCancelled || e.code === Purchases.PURCHASES_ERROR_CODE.PURCHASE_CANCELLED_ERROR) return false;
    throw error;
  }
}

/** Ask the store for what this reader bought before, so that a plan bought on another phone counts here. */
export async function restore(reader: string): Promise<void> {
  await as(reader);
  await Purchases.restorePurchases();
}

/** Where the reader changes or ends the plan: the store's own page. */
export function manage() {
  void Linking.openURL(
    Platform.OS === 'ios'
      ? 'https://apps.apple.com/account/subscriptions'
      : `https://play.google.com/store/account/subscriptions?sku=${PLAN}&package=app.celsus.mobile`,
  );
}
