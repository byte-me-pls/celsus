/**
 * Sign release builds with Celsus's upload key, when it is given: the Play Store takes only builds signed with
 * the key it was first given. The key stays outside the repository; its place and passwords come from the
 * environment of the build:
 *
 *   CELSUS_UPLOAD_STORE_FILE      the keystore, an absolute path
 *   CELSUS_UPLOAD_STORE_PASSWORD
 *   CELSUS_UPLOAD_KEY_ALIAS
 *   CELSUS_UPLOAD_KEY_PASSWORD
 *
 * Without them a release build is signed with the debug key, as Expo makes it: good for trying on a phone,
 * refused by the store.
 */
const { withAppBuildGradle } = require('expo/config-plugins');

const RELEASE = `
        release {
            if (System.getenv('CELSUS_UPLOAD_STORE_FILE')) {
                storeFile file(System.getenv('CELSUS_UPLOAD_STORE_FILE'))
                storePassword System.getenv('CELSUS_UPLOAD_STORE_PASSWORD')
                keyAlias System.getenv('CELSUS_UPLOAD_KEY_ALIAS')
                keyPassword System.getenv('CELSUS_UPLOAD_KEY_PASSWORD')
            }
        }`;

module.exports = function releaseSigning(config) {
  return withAppBuildGradle(config, (gradle) => {
    let text = gradle.modResults.contents;
    if (text.includes('CELSUS_UPLOAD_STORE_FILE')) return gradle;
    text = text.replace(/signingConfigs \{\n(\s+debug \{[^}]*\})/, (all) => `${all}${RELEASE}`);
    text = text.replace(
      /(release \{\n(?:\s*\/\/.*\n)*)\s*signingConfig signingConfigs\.debug/,
      `$1            signingConfig System.getenv('CELSUS_UPLOAD_STORE_FILE') ? signingConfigs.release : signingConfigs.debug`,
    );
    gradle.modResults.contents = text;
    return gradle;
  });
};
