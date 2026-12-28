// Match the symbols in the standalone phone diary.
const paths = {
  breakfast: "M2 17h20M5 21h14M6.5 17a5.5 5.5 0 0 1 11 0M12 3v5m-2-3 2-2 2 2M5 9l1.5 1.5M19 9l-1.5 1.5M2 13h1m18 0h1",
  lunch: "M17 12a5 5 0 1 1-10 0 5 5 0 0 1 10 0M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5M19 5l-1.5 1.5M5 19l1.5-1.5M19 19l-1.5-1.5",
  dinner: "M21 14a9 9 0 1 1-11-11 9 9 0 0 0 11 11ZM17 3v5m-2.5-2.5h5",
  snacks: "M12 8C3 3 0 13 8 21q2 1 4-1 2 2 4 1C24 13 21 3 12 8ZM12 8q-1-4-3-5M14 5q3 0 4-3-3 0-4 3",
  bowl: "M2 11h20c-1 6-5 9-10 9s-9-3-10-9Zm6 10h8M7 8l10-6M12 8l9-3",
  flame: "M12 2c1 6-5 7-4 11-2-1-2-3-2-4-6 10 5 16 11 11 5-4 3-11-5-18Z",
  right: "M9 5l7 7-7 7",
  down: "M5 9l7 7 7-7",
  more: "M5 12v.01M12 12v.01M19 12v.01",
  minus: "M5 12h14",
  copy: "M8 8h11q2 0 2 2v9q0 2-2 2h-9q-2 0-2-2ZM16 8V5q0-2-2-2H5Q3 3 3 5v9q0 2 2 2h3",
  barcode: "M3 5v14M7 5v14M11 5v14M14 5v14M18 5v14M21 5v14",
  quick: "M13 2 4 13h7l-1 9 9-12h-7z",
  library: "M4 4v16M8 4v16m4-16v16m3-16 5 15",
  swap: "M3 7h17m-5-5 5 5-5 5M21 17H4m5-5-5 5 5 5",
  target: "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM16 12a4 4 0 1 1-8 0 4 4 0 0 1 8 0ZM12 12l9-9",
  water: "M12 2C9 7 5 10.5 5 14.5a7 7 0 0 0 14 0C19 10.5 15 7 12 2ZM8.5 14.5q0 2.5 2.5 3.3",
  note: "M6 3h12q2 0 2 2v10l-6 6H6q-2 0-2-2V5q0-2 2-2ZM14 21v-6h6M8 8h8M8 12h4",
  weight: "M5 3h14q2 0 2 2v14q0 2-2 2H5q-2 0-2-2V5q0-2 2-2ZM7 9q5-4 10 0M12 12l2-3",
  fat: "M5 19L19 5M9 7a2 2 0 1 1-4 0 2 2 0 0 1 4 0ZM19 17a2 2 0 1 1-4 0 2 2 0 0 1 4 0Z",
  pulse: "M2 12h5l3-9 4 18 3-9h5",
  bike: "M9 16a3.75 3.75 0 1 1-7.5 0 3.75 3.75 0 1 1 7.5 0Zm13.5 0a3.75 3.75 0 1 1-7.5 0 3.75 3.75 0 1 1 7.5 0ZM5.25 16 9 8h7.2M6.5 5H10M8 5l4 11H5.25M12 16l4.2-8m2.55 8L15 4h-2",
  walk: "M15.5 4a1.6 1.6 0 1 1-3.2 0 1.6 1.6 0 1 1 3.2 0ZM5 12l2-4 5-1 3 4 4 1m-7-5-2 7 4.5 3 1.5 5m-6-8-1.5 4-4.5 3",
  swim: "M2 15q2.5-2.5 5 0t5 0t5 0t5 0M2 20q2.5-2.5 5 0t5 0t5 0t5 0M5 14l7-6-4-3-5 1m9 2 4 6m4-6a2 2 0 1 1-4 0 2 2 0 1 1 4 0Z",
  lift: "m6 3 3 3-3 3-3-3zm9 15 3-3 3 3-3 3zM8 8l8 8M2 8l6-6m8 20 6-6M2 5l3-3m14 20 3-3",
  // The dialogs' own controls.
  close: "M6 6l12 12M18 6L6 18",
  search: "M17 10.5a6.5 6.5 0 1 1-13 0 6.5 6.5 0 0 1 13 0ZM15.2 15.2 20.5 20.5",
  missing: "M17 10.5a6.5 6.5 0 1 1-13 0 6.5 6.5 0 0 1 13 0ZM15.2 15.2l5.3 5.3M8.3 8.3l4.4 4.4m0-4.4-4.4 4.4",
  arrow: "M4 12h16m-6-6 6 6-6 6",
  back: "M20 12H4m6-6-6 6 6 6",
  plus: "M12 5v14M5 12h14",
  list: "M9 6h12M9 12h12M9 18h12M3.5 6h1.6M3.5 12h1.6M3.5 18h1.6",
  check: "M5 12.5 9.5 17 19 7",
  reset: "M4 4v5h5M4.5 9a8 8 0 1 1-.4 5",
  pencil: "m14 6 4 4M4 20l1-4.5L16.2 4.3a2 2 0 0 1 2.9 0l.6.6a2 2 0 0 1 0 2.9L8.5 19z",
  sliders: "M3 6h9m4 0h5M3 12h3m4 0h11M3 18h12m4 0h2M16 6a2 2 0 1 1-4 0 2 2 0 0 1 4 0ZM10 12a2 2 0 1 1-4 0 2 2 0 0 1 4 0ZM19 18a2 2 0 1 1-4 0 2 2 0 0 1 4 0Z",
  timer: "M20 13.5a8 8 0 1 1-16 0 8 8 0 0 1 16 0ZM12 9.5v4l2.5 2M9.5 2h5M12 2v3.5M18.5 6l1.5 1.5",
};

const activities = [
  ["bike", /\b((e-?)?bik(e|ing)|(bi|uni)?cycl|spin\b|spinning)/i],
  ["swim", /\bsw[ia]m/i],
  ["lift", /\b(weights?\b|weight-?lift|lift|powerlift|dead-?lift|dumbbell|barbell|kettlebell|strength|resistance)/i],
  ["walk", /\b(walk|runs?\b|running|runner|jog|hik(e|ing)|treadmill)/i],
] as const;

export function mealIcon(meal: string) {
  switch (meal.trim().toLowerCase().split(/\s+/)[0]) {
    case "breakfast": return "breakfast";
    case "lunch": return "lunch";
    case "dinner": return "dinner";
    case "snack":
    case "snacks": return "snacks";
    default: return "bowl";
  }
}

/** The first sport its name mentions. */
export function activityIcon(name: string): keyof typeof paths {
  let first: keyof typeof paths = "pulse", at = Infinity;
  for (const [icon, words] of activities) {
    const found = name.search(words);
    if (found >= 0 && found < at) [first, at] = [icon, found];
  }
  return first;
}

export function DiaryIcon({ name, size = 16 }: { name: keyof typeof paths; size?: number }) {
  return (
    <svg aria-hidden="true" width={size} height={size} viewBox="0 0 24 24"
      fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
      <path d={paths[name]} />
    </svg>
  );
}
