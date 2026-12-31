// Follow the reply as it is written, until the user scrolls up to read.

/** Closer than this to the bottom counts as at the bottom. */
const NEAR = 40;

export interface Box {
  scrollTop: number;
  scrollHeight: number;
  clientHeight: number;
}

/**
 * Whether to keep following after a scroll. Only a move upwards, away from the
 * bottom, stops it: growing content does not.
 */
export function follows(was: boolean, lastTop: number, box: Box): boolean {
  if (box.scrollHeight - box.clientHeight - box.scrollTop < NEAR) return true;
  return box.scrollTop < lastTop ? false : was;
}

/**
 * Whether the thread went up by a screen or more: too far for a prompt that
 * shrinks, so somebody asked for it.
 */
export function jumped(lastTop: number, box: Box): boolean {
  return lastTop - box.scrollTop >= box.clientHeight;
}
