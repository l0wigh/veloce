// When the top island shrinks: past 24px of scroll, and back only under 14px,
// so that a scroll hovering around the threshold does not make it flicker.
const THRESHOLD = 24;
const HYSTERESIS = 10;

export function compaction(compact: boolean, scrollTop: number): boolean {
  return compact ? scrollTop >= THRESHOLD - HYSTERESIS : scrollTop > THRESHOLD;
}
