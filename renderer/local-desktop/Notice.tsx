import type { ReactNode } from "react";

export function Icon({ d, size = 16 }: { d: string; size?: number }) {
  return <svg width={size} height={size} viewBox="0 0 24 24" stroke="currentColor" strokeWidth="1.7"
    fill="none" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d={d} />
  </svg>;
}

const ring = "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z";

/** One short result, green or red, with its mark. */
export function Notice({ bad, role, children }: { bad?: boolean; role?: "alert"; children: ReactNode }) {
  return <p role={role} className={bad ? "update-alert bad" : "update-alert"}>
    <Icon d={ring + (bad ? "M12 7.5V13m0 3.3h.01" : "M8 12.5l2.7 2.7L16 9.5")} />
    <span>{children}</span>
  </p>;
}
