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

The library: add a PDF and it stands on the shelf as a spine with its title down it. The file is copied into the
app's own folder, and the list of books is kept beside it in `library.json`. Tap a book and the engine counts what
there is to translate in it; the count is kept, so it is made once. A book can be removed.

Reading and translating are not there yet.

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

The app is built for `arm64-v8a` and `x86_64` only: 64-bit phones and the emulator.

## Building for iOS

On a Mac with Xcode:

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
cd modules/celsus-engine && npm install && npm run build:ios
cd ../../app && npm install && npx expo run:ios
```

This has not been run yet.

## Adding to what the engine offers

Add a function, record or object to `crates/celsus-mobile/src/lib.rs` with the `uniffi` attributes the file already
uses, run `npm run build:android`, and import it from `celsus-engine`. Calls run on the thread that draws the screen,
so keep each one short: ask for a page at a time, not a whole book.
