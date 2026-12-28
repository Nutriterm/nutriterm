import styles from "./Profile.module.css";

const lines = {
  energy: "M12 2c2 6-1 7 3 10 2-1 2-3 2-4 5 5 4 14-5 14S2 13 8 8c0 2 1 3 1 3 3-3 3-6 3-9Z",
  measures: "M3 3v17h18M6 14l4-5 4 4 7-8",
  personal: "M16 7a4 4 0 1 1-8 0 4 4 0 0 1 8 0ZM4 21v-1a6 6 0 0 1 6-6h4a6 6 0 0 1 6 6v1",
  activity: "M2 12h5l3-9 4 18 3-9h5",
  nutrition: "M3 6h9m4 0h5M3 12h3m4 0h11M3 18h12m4 0h2M16 6a2 2 0 1 1-4 0 2 2 0 0 1 4 0ZM10 12a2 2 0 1 1-4 0 2 2 0 0 1 4 0ZM19 18a2 2 0 1 1-4 0 2 2 0 0 1 4 0Z",
  goal: "M21 11a9 9 0 1 1-8-8M17 12a5 5 0 1 1-5-5M12 12l8-8m-4 4V4l3-2v3h3l-2 3z",
  guide: "M3 6l2 2 3-4M3 13l2 2 3-4M4 20h3M12 6h9M12 13h9M12 20h9",
  calendar: "M6 5h12a2 2 0 0 1 2 2v11a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2ZM4 10h16M8 3v4M16 3v4",
  diary: "M7 17 17 7M9 7h8v8",
};

export function ProfileIcon({ name, size = 19 }: { name: keyof typeof lines; size?: number }) {
  return <svg aria-hidden="true" data-icon={name} className={styles.icon} width={size} height={size}
    viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.75"
    strokeLinecap="round" strokeLinejoin="round">
    <path d={lines[name]} />
  </svg>;
}
