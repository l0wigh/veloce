// Words shared by the steps of the assistant; each step has its own file too.
import { messages } from "../../lib/i18n";

export const t = messages(
  {
    title: "Setup",
    progress: "Step {n} of {total}: {label}",
    step_choose: "Choose AI",
    step_connect: "Connect",
    step_bot: "First bot",
    back: "Back",
    next: "Continue",
    later: "Later",
    close: "Leave the setup",
    log: "Install log",
    offline: "You are offline. Nothing is sent until the connection is back.",
    reconnecting: "Reconnecting to the server…",
    retry: "Try again",
    unsupported: "Your version of Veloce cannot do this yet.",
    quit_title: "Leave the setup?",
    quit_message: "What you did is kept on this device. You can resume from the home screen.",
    quit_confirm: "Leave for now",
  },
  {
    title: "Configuration",
    progress: "Étape {n} sur {total} : {label}",
    step_choose: "Choisir son IA",
    step_connect: "Connecter",
    step_bot: "Premier bot",
    back: "Retour",
    next: "Continuer",
    later: "Plus tard",
    close: "Quitter la configuration",
    log: "Journal d’installation",
    offline: "Vous êtes hors ligne. Rien n’est envoyé tant que la connexion n’est pas revenue.",
    reconnecting: "Reconnexion au serveur en cours…",
    retry: "Réessayer",
    unsupported: "Votre version de Veloce ne sait pas encore faire cela.",
    quit_title: "Quitter la configuration ?",
    quit_message:
      "Ce que vous avez fait est conservé sur cet appareil. Vous pourrez reprendre depuis l’accueil.",
    quit_confirm: "Quitter pour l’instant",
  },
);
