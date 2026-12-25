// Interface state shared between screens.
class Ui {
  /** The permissions window, mounted by the shell. It only opens when asked for. */
  permissionsOpen = $state(false);
  /** The request it shows (`keyOf`). */
  permissionKey = $state<string>();
  /** The requests whose toast was closed without an answer. */
  permissionsAway = $state<string[]>([]);

  /** The drawer of a phone: recent conversations, limits, processes, update. */
  drawerOpen = $state(false);

  /** The height the toast or the pill takes under the top bar, set by the shell. */
  islandExtra = $state(0);

  /** Opens the window on this request, or on the one that expires first. */
  review(key?: string) {
    this.permissionKey = key;
    // Looked at again: closing the window brings the toast back.
    this.permissionsAway = [];
    this.permissionsOpen = true;
  }
}

export const ui = new Ui();
