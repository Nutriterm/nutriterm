import { useId, type ComponentProps, type ReactNode } from "react";
import { DiaryIcon } from "../diary/DiaryIcon";
import { ModalOverlay } from "../diary/ModalOverlay";
import { SheetTitle } from "../diary/SheetControls";
import { ProfileIcon } from "./ProfileIcon";
import profile from "./Profile.module.css";
import styles from "./ProfileSheets.module.css";

export type Part = "personal" | "activity" | "goal" | "nutrition";
export type PartInfo = { part: Part; name: string; note: string; fields: ReactNode };

const icons: Record<Part, ComponentProps<typeof ProfileIcon>["name"]> = {
  personal: "personal", activity: "energy", goal: "goal", nutrition: "nutrition",
};

/** The four parts of a profile and what they hold. Each opens its sheet. */
export function PartList({ parts, rows, onOpen }: {
  parts: PartInfo[];
  rows?: boolean;
  onOpen: (part: Part) => void;
}) {
  return (
    <div className={`${profile.card} ${rows ? styles.rows : styles.grid}`}>
      {parts.map(({ part, name, note }) => (
        <button key={part} type="button" data-part={part} aria-haspopup="dialog" onClick={() => onOpen(part)}>
          <ProfileIcon name={icons[part]} />
          <b>{name}</b>
          <small>{note}</small>
          <DiaryIcon name="right" size={14} />
        </button>
      ))}
    </div>
  );
}

export function ProfileSheet({ title, part, note, foot, onClose, children }: {
  title: string;
  part?: Part;
  note?: ReactNode;
  foot: ReactNode;
  onClose: () => void;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <ModalOverlay bare labelledBy={id} onClose={onClose}>
      <SheetTitle id={id} note={note} icon={<ProfileIcon name={part ? icons[part] : "personal"} />}>{title}</SheetTitle>
      <div data-sheet-body="" className={`${profile.profile} ${styles.sheet}`}>{children}</div>
      {foot && <div data-sheet-foot="">{foot}</div>}
    </ModalOverlay>
  );
}
