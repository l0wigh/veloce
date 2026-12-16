// Interface state shared between screens.
class Ui {
  /** The permissions window, mounted by the shell. */
  permissionsOpen = $state(false);
}

export const ui = new Ui();
