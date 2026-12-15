const path = require('path');
const { getDefaultConfig } = require('expo/metro-config');

// The engine module lives beside the app, not under it: let Metro read it, and resolve what it imports from here.
const config = getDefaultConfig(__dirname);
config.watchFolders = [path.resolve(__dirname, '../modules')];
config.resolver.nodeModulesPaths = [path.resolve(__dirname, 'node_modules')];

module.exports = config;
