import Boring from "boring-avatars";
import { cn } from "cn";

/*
 * Colours for the faces, drawn from the brand: violet, its lighter tint,
 * teal and cyan from the logo, and a warm accent so faces stay distinct.
 */
const PALETTE = ["#5b4fd6", "#a796ff", "#2ccceb", "#1f9e8f", "#f2b84b"];

/**
 * An administrator's picture (docs/06 §5): a face from boring-avatars'
 * "beam" style, seeded by their id so a rename keeps it. Decorative: the
 * name is always shown next to it.
 */
export function Avatar({ seed, className }: { seed: string | undefined; className?: string }) {
  // A wrapper, not a bare <svg>: menus and buttons resize their direct svg
  // children to icon size.
  return (
    <span
      aria-hidden
      className={cn(
        "inline-flex size-8 shrink-0 overflow-hidden rounded-full bg-muted ring-1 ring-border",
        className,
      )}
    >
      {seed && (
        <Boring
          name={seed}
          variant="beam"
          colors={PALETTE}
          size="100%"
          square
          className="size-full!"
        />
      )}
    </span>
  );
}
