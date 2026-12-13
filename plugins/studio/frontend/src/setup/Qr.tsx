import qrcode from 'qrcode-generator';
import { useMemo } from 'react';

/**
 * `text` as a QR code, drawn here as one SVG path: no image is fetched, so
 * it works on a venue network with no internet.
 */
export function Qr({
  text,
  label,
  size = 160,
}: {
  text: string;
  /** What the code opens, for a screen reader. */
  label: string;
  size?: number;
}) {
  const { path, count } = useMemo(() => {
    const code = qrcode(0, 'M');
    code.addData(text);
    code.make();
    const n = code.getModuleCount();
    let d = '';
    for (let row = 0; row < n; row++) {
      for (let col = 0; col < n; col++) {
        if (code.isDark(row, col)) d += `M${col + 4} ${row + 4}h1v1h-1z`;
      }
    }
    return { path: d, count: n + 8 };
  }, [text]);
  return (
    <svg
      role="img"
      aria-label={label}
      width={size}
      height={size}
      viewBox={`0 0 ${count} ${count}`}
      shapeRendering="crispEdges"
      className="rounded-md bg-white"
      data-qr={text}
    >
      <path d={path} fill="#000" />
    </svg>
  );
}
