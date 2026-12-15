import Svg, { Path } from 'react-native-svg';

const paths = {
  plus: 'M12 5v14M5 12h14',
  close: 'M6 6l12 12M18 6L6 18',
} as const;

type Props = { name: keyof typeof paths; color: string; size?: number; weight?: number };

export function Icon({ name, color, size = 20, weight = 1.8 }: Props) {
  return (
    <Svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke={color} strokeWidth={weight} strokeLinecap="round">
      <Path d={paths[name]} />
    </Svg>
  );
}
