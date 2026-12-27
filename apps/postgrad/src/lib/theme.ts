import { useCallback, useEffect, useState } from "react";

export type ThemePref = "system" | "dark" | "light";
export type Theme = "dark" | "light";

const KEY = "postgrad.theme";

function readPref(): ThemePref {
  try {
    const v = localStorage.getItem(KEY);
    return v === "dark" || v === "light" ? v : "system";
  } catch {
    return "system";
  }
}

function systemTheme(): Theme {
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

export function useTheme() {
  const [pref, setPrefState] = useState<ThemePref>(readPref);
  const [system, setSystem] = useState<Theme>(systemTheme);
  const theme: Theme = pref === "system" ? system : pref;

  useEffect(() => {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = () => setSystem(mq.matches ? "dark" : "light");
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);

  const setPref = useCallback((p: ThemePref) => {
    setPrefState(p);
    try {
      if (p === "system") localStorage.removeItem(KEY);
      else localStorage.setItem(KEY, p);
    } catch {
      /* private mode: the choice just won't persist */
    }
  }, []);

  return { pref, theme, setPref };
}

/** Canvas colours for the graph. Kept in TS because a <canvas> cannot read CSS variables cheaply per frame. */
export type GraphPalette = {
  concept: string;
  source: string;
  other: string;
  due: string;
  link: string;
  linkActive: string;
  label: string;
  halo: string;
  selected: string;
};

export const graphPalettes: Record<Theme, GraphPalette> = {
  dark: {
    concept: "#8f9dfa",
    source: "#e0b064",
    other: "#8b8e99",
    due: "#f2857f",
    link: "rgba(166,169,180,0.20)",
    linkActive: "rgba(196,203,255,0.75)",
    label: "#d9dbe2",
    halo: "#131417",
    selected: "#ffffff",
  },
  light: {
    concept: "#4651c9",
    source: "#b0660c",
    other: "#7c7f88",
    due: "#cf4037",
    link: "rgba(60,64,80,0.20)",
    linkActive: "rgba(54,64,173,0.75)",
    label: "#2a2c33",
    halo: "#f6f6f3",
    selected: "#14151a",
  },
};
