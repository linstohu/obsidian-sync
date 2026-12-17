import { cn } from "cn";
import { useMemo } from "react";
import { IDENTICON_SIZE, identicon } from "@/lib/identicon";

/**
 * An administrator's picture: a GitHub-style identicon from their id
 * (docs/06 §5). Decorative: the name is always shown next to it.
 */
export function Avatar({ seed, className }: { seed: string | undefined; className?: string }) {
  const icon = useMemo(() => (seed ? identicon(seed) : undefined), [seed]);
  // One cell of padding around the 5×5 grid, as GitHub does.
  const view = IDENTICON_SIZE + 1;
  // A wrapper, not a bare <svg>: menus and buttons resize their direct svg
  // children to icon size.
  return (
    <span
      aria-hidden
      className={cn(
        "inline-flex size-8 shrink-0 overflow-hidden rounded-md bg-muted ring-1 ring-border ring-inset",
        className,
      )}
    >
      <svg
        viewBox={`-0.5 -0.5 ${view} ${view}`}
        shapeRendering="crispEdges"
        className="size-full! fill-[oklch(0.6_0.15_var(--hue))] dark:fill-[oklch(0.74_0.13_var(--hue))]"
        style={{ "--hue": icon?.hue ?? 0 } as React.CSSProperties}
      >
        {icon?.cells.map((on, i) =>
          on ? (
            <rect
              // biome-ignore lint/suspicious/noArrayIndexKey: the grid never reorders
              key={i}
              x={i % IDENTICON_SIZE}
              y={Math.floor(i / IDENTICON_SIZE)}
              width={1}
              height={1}
            />
          ) : null,
        )}
      </svg>
    </span>
  );
}
