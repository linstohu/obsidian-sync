import { cn } from "cn";
import { useId } from "react";

/*
 * The Obsync mark (docs/06 §5). A tile of dark volcanic glass, after the
 * stone the product is named for, with one faint facet. On it an "O" is cut
 * in two and the halves slide apart, so the opening reads as an "S" and the
 * whole as motion: O for Obsync, S for sync, two colours for the two ends
 * that sync. public/favicon.svg is the same drawing; keep them in step.
 */
export function LogoMark({ className }: { className?: string }) {
  const id = useId();
  return (
    <svg aria-hidden viewBox="0 0 32 32" className={cn("size-7 shrink-0", className)}>
      <defs>
        <linearGradient id={`${id}tile`} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="#34325b" />
          <stop offset="1" stopColor="#0a0917" />
        </linearGradient>
        <linearGradient id={`${id}top`} x1="0" y1="0" x2="1" y2="0">
          <stop offset="0" stopColor="#ab95ff" />
          <stop offset="1" stopColor="#dcc1ff" />
        </linearGradient>
        <linearGradient id={`${id}bottom`} x1="1" y1="0" x2="0" y2="0">
          <stop offset="0" stopColor="#2ccceb" />
          <stop offset="1" stopColor="#8debe5" />
        </linearGradient>
      </defs>
      <rect width="32" height="32" rx="8" fill={`url(#${id}tile)`} />
      <path d="M0 8a8 8 0 0 1 8-8h14L4 32H8a8 8 0 0 1-8-8z" fill="#fff" opacity=".06" />
      <rect
        x=".5"
        y=".5"
        width="31"
        height="31"
        rx="7.5"
        fill="none"
        stroke="#fff"
        strokeOpacity=".12"
      />
      <g fill="none" strokeWidth="4.2" strokeLinecap="round">
        <path d="M11.5 16a6.8 6.8 0 0 1 13.6 0" stroke={`url(#${id}top)`} />
        <path d="M20.5 16a6.8 6.8 0 0 1-13.6 0" stroke={`url(#${id}bottom)`} />
      </g>
    </svg>
  );
}

/** The mark and the product name, as in the sidebar. */
export function Logo({ name, className }: { name: string; className?: string }) {
  return (
    <span className={cn("flex items-center gap-2.5", className)}>
      <LogoMark />
      <span className="font-heading text-[17px] font-semibold tracking-[-0.02em]">{name}</span>
    </span>
  );
}
