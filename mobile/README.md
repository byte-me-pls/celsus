# Celsus on the phone

An Expo (React Native) app with the Rust engine inside it. The PDF is read and laid out on the phone; nothing here
sends it anywhere.

| | |
| --- | --- |
| `app/` | the Expo app |
| `modules/celsus-engine/` | the engine as a React Native module: TypeScript generated from `crates/celsus-mobile` |
| `../crates/celsus-mobile/` | what the engine offers the app, in Rust |

The app needs a development build; Expo Go cannot load the engine.

## What it does today

Every screen of the design is there. Some of them have nothing behind them yet and say so when pressed.

Working: the library and its shelves, folders of lecture notes, search by title, author and folder, adding and
removing PDFs, reading a PDF as its pages are drawn, or its text reflowed to the phone, translating a PDF and
reading the translation side by side with the original, sharing the translated PDF, stopping a translation and
going on with it, translating in the background (with a notification on Android), the report of what a
translation left in the original, signing in with a code sent by email and translating with Celsus's own service
(20 pages free a month), buying pages (a pack, or the monthly plan) through RevenueCat, deleting the account, the
reading and language settings, keeping your own API key in the phone's secure storage and testing the
connection, reading scanned pages on the phone once the scan reader is downloaded (Account, Scanned pages), and
the camera: photographing one page or several, or choosing photos, each straightened and evened out, then put on
the shelf as a PDF to translate.

Not built: signing in with Apple or Google, syncing, searching inside books, rewarded ads.

## Translating

The engine does it all (`crates/celsus-mobile/src/translate.rs`): it reads the PDF, sends the text of each page to an
OpenAI-compatible provider, and writes the translated PDF beside the original in the app's own folder. What it is
given is kept in a file next to the book, so a translation that stops and starts again asks for nothing twice.

Who is asked, in this order:

- **Your own key** (Account, Your own key), if one is stored. The key is kept in the phone's secure storage, handed to
  the engine when a translation starts, and never written to a file or put in a message.
- **Celsus's service**, when signed in (`../supabase`). The engine sends the text to the `translate` function with
  the reader's access token; the function passes it to the model Celsus pays for and takes the characters from the
  reader's allowance. The app is pointed at a Supabase project at build time:

  ```sh
  # mobile/app/.env, not committed
  EXPO_PUBLIC_SUPABASE_URL=https://<project>.supabase.co
  EXPO_PUBLIC_SUPABASE_ANON_KEY=<the project's anon key>
  ```

  Without them the app offers no sign-in. The anon key is public by design; the database's rules decide what it
  may do. Signing in keeps a refresh token in the secure storage and the access token in memory alone.
- **The test provider**, otherwise. It is `crates/celsus-testapi` running inside the app: it speaks the OpenAI
  protocol and gives the text back with accents on its vowels. It shows the whole path working and translates
  nothing. It listens on the phone alone, on a port and with a key made anew each time the app starts.

Where text may be sent is checked by the engine, not by the screen: `https://` anywhere; plain `http://` only to the
phone itself, or to an address on your own network when the provider is "A model on your home network". An address
with a name, a password or a `?` in it is refused. Android's backup of the app's files is switched off.

To run the test provider on a computer instead, for a phone or another program to talk to:

```sh
cargo run -p celsus-testapi                      # this computer alone, 127.0.0.1:8787, prints a new key
cargo run -p celsus-testapi -- --listen 0.0.0.0:8787   # the network too, over plain HTTP: a network you trust only
```

The models it offers choose what happens: `celsus-test` answers, `celsus-test-no-credit` says the account is out of
credit, `celsus-test-busy` turns every other request away with "too many requests".

A made-up sample library (`app/src/sample.ts`) is switched on to begin with, so there is something to look at;
Account switches it off.

## Building for Android

You need Rust with the Android targets, `cargo-ndk`, the Android SDK with an NDK, Node, and JDK 17.

```sh
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk
```

Build the engine and generate its bindings (set `ANDROID_NDK_HOME` to your NDK first):

```sh
cd modules/celsus-engine
npm install
npm run build:android
```

Then the app:

```sh
cd ../../app
npm install
npx expo run:android
```

`npm run build:android` is needed again whenever `crates/celsus-mobile` or what it depends on changes. The generated
TypeScript under `modules/celsus-engine/src/generated` is committed, so the app typechecks without a Rust build; the
libraries themselves (`android/src/main/jniLibs`) are not.

The app is built for `arm64-v8a` only, 64-bit phones, which keeps it about half the size. To run it on the emulator, add
`x86_64` to `buildArchs` in `app/app.json` for that build. The camera's barcode scanner is left out: the app reads
no barcodes, and it took 5 MB. For that `expo-camera` is built from source (`package.json`, `expo.autolinking`): the
prebuilt one brings the scanner along whatever the setting says.

Release builds run R8 over the Java and Kotlin code, drop unused resources and compress the native libraries
(`expo-build-properties` in `app/app.json`); the keep rules there protect the engine's and RevenueCat's classes. The
OCR crate is taken from `third_party/pure-onnx-ocr` with only the PNG and JPEG image formats, not every one `image`
knows. The release APK comes to about 27 MB, most of it the engine (tract, which runs the reading models, is the
larger half).

### Release builds

Copy `app/.env.example` to `app/.env` and fill it in: the Supabase project and RevenueCat's public keys. To sign
for the Play Store, give the upload key in the environment of the build (see `app/plugins/release-signing.js`):

```sh
export CELSUS_UPLOAD_STORE_FILE=/path/to/upload.keystore CELSUS_UPLOAD_STORE_PASSWORD=... \
  CELSUS_UPLOAD_KEY_ALIAS=upload CELSUS_UPLOAD_KEY_PASSWORD=...
cd app && npx expo prebuild --platform android && cd android && ./gradlew bundleRelease
```

The store's texts and the privacy policy are in `store/`. The accounts and settings to make before a release, step by step, are in
`GOING-LIVE.md`.

## Building for iOS

On a Mac with Xcode:

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
cd modules/celsus-engine && npm install && npm run build:ios
cd ../../app && npm install && npx expo run:ios
```

This has not been run yet.

## Adding to what the engine offers

Add a function, record or object to `crates/celsus-mobile/src` with the `uniffi` attributes the file already
uses, run `npm run build:android`, and import it from `celsus-engine`. Calls run on the thread that draws the screen,
so keep each one short: ask for a page at a time, not a whole book. Work that takes long runs on a thread of the
engine's own and is asked how far it is, as `Translation` and `Probe` are.
