import type { ReactNode } from "react";

interface Props {
  title: string;
  note?: ReactNode;
  right?: ReactNode;
  children: ReactNode;
  className?: string;
}

/** A numbered panel section (`01 FORMAT`), numbered by CSS counters. */
export function Section({ title, note, right, children, className = "" }: Props) {
  return (
    <section className={`panel p-4 ${className}`}>
      <div className="panel-head">
        <span className="idx" />
        <h2>{title}</h2>
        {note != null && <span className="head-note">{note}</span>}
        {right != null && <span className="ml-auto">{right}</span>}
      </div>
      {children}
    </section>
  );
}
