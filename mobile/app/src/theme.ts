/** The colours of the desktop app (`crates/celsus-desktop/ui/style.css`), so both look like one product. */
export const colors = {
  black: '#000000',
  ground: '#0a0a09',
  raised: '#161513',
  raised2: '#201e1b',
  line: '#33302c',
  line2: '#5a544c',
  ink: '#f4efe8',
  ink2: '#d9d3c9',
  soft: '#a39d94',
  ember: '#ffa45c',
  onEmber: '#0b0a09',
  done: '#5fd35f',
} as const;

export const fonts = {
  serif: 'InstrumentSerif_400Regular',
  sans: 'DMSans_400Regular',
  medium: 'DMSans_500Medium',
  semibold: 'DMSans_600SemiBold',
  serifItalic: 'InstrumentSerif_400Regular_Italic',
} as const;

/** Book cloths: the spine's colour and the colour of what is printed on it. */
export const cloths = [
  { cloth: '#24382e', ink: '#e9e2cf' },
  { cloth: '#cdbb98', ink: '#2a2118' },
  { cloth: '#222c40', ink: '#e3e8f2' },
  { cloth: '#e6dac4', ink: '#3b332a' },
  { cloth: '#1c1b19', ink: '#f1c39a' },
  { cloth: '#6e5a48', ink: '#f6ead8' },
  { cloth: '#2a3d42', ink: '#e4eef0' },
  { cloth: '#3a2a3c', ink: '#f0e4ee' },
  { cloth: '#b5622e', ink: '#160e07' },
  { cloth: '#4f2622', ink: '#f6e8d2' },
  { cloth: '#55503f', ink: '#f1ead8' },
] as const;
