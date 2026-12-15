import Svg, { Circle, Path } from 'react-native-svg';

type Shape = { d?: string; circle?: [number, number, number] };

const icons = {
  plus: [{ d: 'M12 5v14M5 12h14' }],
  close: [{ d: 'M6 6l12 12M18 6L6 18' }],
  library: [{ d: 'M5 4v16M9.5 4v16M13 6l5 13.5M3 20h18' }],
  translations: [{ d: 'M4 6h9M8.5 4v2M6 6c.5 4 3 7 6 8M11 6c-.5 4-3 7-7 8M13 20l4-9 4 9M14.5 17h5' }],
  account: [{ circle: [12, 8.5, 3.5] }, { d: 'M5 20c.8-3.6 3.6-5.5 7-5.5s6.2 1.9 7 5.5' }],
  camera: [{ d: 'M4 8h3l1.5-2h7L17 8h3v11H4z' }, { circle: [12, 13, 3.2] }],
} satisfies Record<string, Shape[]>;

export type IconName = keyof typeof icons;

type Props = { name: IconName; color: string; size?: number; weight?: number };

export function Icon({ name, color, size = 20, weight = 1.8 }: Props) {
  const shapes: Shape[] = icons[name];
  return (
    <Svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke={color}
      strokeWidth={weight}
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      {shapes.map((shape, i) =>
        shape.circle ? (
          <Circle key={i} cx={shape.circle[0]} cy={shape.circle[1]} r={shape.circle[2]} />
        ) : (
          <Path key={i} d={shape.d} />
        ),
      )}
    </Svg>
  );
}
