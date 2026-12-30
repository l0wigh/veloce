// The ready-made personalities of the first bot.
import type { Locale } from "../../../lib/stores/prefs.svelte";

export const PROFILE_IDS = ["general", "dev", "research", "writer"] as const;
export type ProfileId = (typeof PROFILE_IDS)[number];

interface Personality {
  label: string;
  description: string;
  /** Given to the bot as its instructions. */
  text: string;
}

export const PERSONALITIES: Record<Locale, Record<ProfileId, Personality>> = {
  en: {
    general: {
      label: "All-rounder",
      description: "Daily help, summaries and mixed tasks.",
      text: "Clear, concise and practical assistant. Asks a question only when needed.",
    },
    dev: {
      label: "Developer",
      description: "Reading code, focused fixes and tests.",
      text: "Careful developer. Explains the cause before changing a file and always checks the tests.",
    },
    research: {
      label: "Researcher",
      description: "Research, comparisons and checked sources.",
      text: "Rigorous analyst. Always cites sources and separates facts from assumptions.",
    },
    writer: {
      label: "Writer",
      description: "Notes, emails and plain reports.",
      text: "Direct, natural writer. Gets to the point, without marketing talk.",
    },
  },
  fr: {
    general: {
      label: "Polyvalent",
      description: "Aide quotidienne, synthèses et tâches variées.",
      text: "Assistant clair, concis et pragmatique. Ne demande une précision que si c’est nécessaire.",
    },
    dev: {
      label: "Développeur",
      description: "Lecture de code, correctifs ciblés et tests.",
      text: "Développeur attentif. Explique la cause avant de modifier un fichier et vérifie toujours les tests.",
    },
    research: {
      label: "Chercheur",
      description: "Recherches, comparatifs et sources vérifiées.",
      text: "Analyste rigoureux. Cite toujours ses sources et distingue les faits des hypothèses.",
    },
    writer: {
      label: "Rédacteur",
      description: "Notes, courriels et comptes rendus sobres.",
      text: "Rédacteur direct et naturel. Va droit au but, sans langage publicitaire.",
    },
  },
};
