import type { CSSProperties } from "react";
import { scatter } from "../lib/scatter";

// Living layers for the landscape themes, drawn between the photo and the text. Positions are percentages of the
// photo itself (the stage is sized like `background-size: cover`), so effects stay on the sun, water or stars at any
// screen shape. Only transform and opacity animate; scenery-motion.css hides everything for reduced motion.

type Particle = ReturnType<typeof scatter>[number];

/** Spreads scattered particles over a box of the photo, given as left/right and top/bottom percentages. */
function particles(count: number, seconds: number, [x0, x1]: [number, number], [y0, y1]: [number, number], className: string) {
  return scatter(count, seconds).map((p: Particle, i) => <span key={`${className}${i}`} className={className} style={{
    left: `${x0 + (p.x / 99) * (x1 - x0)}%`, top: `${y0 + (p.y / 89) * (y1 - y0)}%`,
    "--t": `${p.t}s`, "--d": `${p.d}s`, "--s": p.s, "--drift": `${p.drift}px`,
  } as CSSProperties} />);
}

const at = (x: number, y: number, extra: Record<string, string | number> = {}) => ({ left: `${x}%`, top: `${y}%`, ...extra }) as CSSProperties;

// The bright diffraction stars of the nebula photo: x, y, size.
const nebulaStars = [[36.4, 9.7, 1], [40.6, 18.6, 1.4], [87, 23, 1.5], [75.5, 31, .9], [45, 37.5, .8], [21, 83, 1], [92.5, 95, 1.3]] as const;

export function LandscapeMotion({ theme }: { theme: string }) {
  return <div className={`lm lm-${theme}`} aria-hidden="true"><div className="lm-stage">
    {theme === "rungsuong" && <>
      <span className="lm-shaft" style={at(22, -10, { "--d": "0s" })} /><span className="lm-shaft" style={at(46, -10, { "--d": "-6s" })} />
      {[[24, 34, 0], [40, 46, -17], [54, 40, -31]].map(([y, t, d]) => <span key={y} className="lm-fog" style={at(0, y, { "--t": `${t}s`, "--d": `${d}s` })} />)}
      {particles(26, 9, [2, 98], [52, 94], "lm-firefly")}
      {particles(10, 16, [0, 100], [0, 40], "lm-leaf")}
    </>}
    {theme === "hoguong" && <>
      <span className="lm-fog lm-lake-mist" style={at(0, 34, { "--t": "52s", "--d": "-9s" })} />
      <span className="lm-fog lm-lake-mist" style={at(0, 37, { "--t": "38s", "--d": "-27s" })} />
      {particles(40, 4.5, [4, 94], [47, 96], "lm-glint")}
      {particles(4, 9, [12, 80], [58, 90], "lm-ripple")}
      {particles(5, 26, [0, 10], [6, 30], "lm-bird")}
    </>}
    {theme === "bienbinhminh" && <>
      <span className="lm-rays" style={at(39.5, 17.3)} />
      <span className="lm-sun" style={at(39.5, 17.3)} />
      {particles(34, 3, [35.5, 43.5], [46, 66], "lm-glint")}
      {particles(18, 5, [3, 97], [47, 57], "lm-glint")}
      {particles(6, 24, [0, 14], [10, 34], "lm-bird")}
      {particles(14, 12, [0, 100], [45, 92], "lm-mote")}
    </>}
    {theme === "cucquang" && <>
      <span className="lm-curtain" /><span className="lm-curtain lm-curtain-b" />
      <span className="lm-glow lm-glow-green" style={at(50, 72)} /><span className="lm-glow lm-glow-red" style={at(50, 55)} />
      {particles(60, 4, [0, 100], [0, 55], "lm-star")}
      <span className="lm-meteor" style={at(70, 8, { "--t": "13s", "--d": "-4s" })} />
    </>}
    {theme === "nganha" && <>
      <span className="lm-glow lm-glow-milky" style={at(44, 28)} />
      {particles(90, 4.5, [0, 100], [0, 74], "lm-star")}
      {[[64, 6, 9, -2], [86, 20, 14, -9], [38, 12, 19, -5]].map(([x, y, t, d]) => <span key={x} className="lm-meteor" style={at(x, y, { "--t": `${t}s`, "--d": `${d}s` })} />)}
    </>}
    {theme === "tinhvan" && <>
      <span className="lm-glow lm-glow-gas" style={at(28, 52)} /><span className="lm-glow lm-glow-blue" style={at(66, 20)} />
      {nebulaStars.map(([x, y, s], i) => <span key={i} className="lm-flare" style={at(x, y, { "--s": s, "--t": `${4 + (i % 3) * 1.4}s`, "--d": `${-i * 1.1}s` })} />)}
      {particles(45, 4, [0, 100], [0, 40], "lm-star")}
      {particles(28, 18, [0, 100], [35, 96], "lm-mote")}
      <span className="lm-meteor" style={at(80, 4, { "--t": "17s", "--d": "-8s" })} />
    </>}
  </div></div>;
}
