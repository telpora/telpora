import * as React from "react";
import { cn } from "../lib/cn";

export interface TelporaMarkProps extends React.SVGProps<SVGSVGElement> {
  /** Compact variant omits the ghost arc for crisp rendering under ~32px. */
  variant?: "compact" | "full";
}

/**
 * Telpora "Expose" brand mark reading `--brand-accent` and `currentColor`.
 * Single source of truth: `selfhosted/docs/brand/README.md`.
 */
export function TelporaMark({
  variant = "compact",
  className,
  ...props
}: TelporaMarkProps) {
  if (variant === "full") {
    return (
      <svg
        xmlns="http://www.w3.org/2000/svg"
        viewBox="0 0 64 64"
        aria-hidden="true"
        className={cn("size-10 shrink-0", className)}
        {...props}
      >
        <path
          d="M18 38 A14 14 0 0 0 46 38"
          fill="none"
          stroke="currentColor"
          strokeWidth="5"
          opacity="0.38"
          strokeLinecap="round"
        />
        <path
          fillRule="evenodd"
          d="M18 38 A14 14 0 0 1 46 38 Z M32 27.1 A3.4 3.4 0 1 0 32 33.9 A3.4 3.4 0 1 0 32 27.1 Z"
          fill="var(--brand-accent)"
        />
        <rect
          x="6"
          y="35.2"
          width="52"
          height="6.8"
          rx="3.4"
          fill="currentColor"
        />
      </svg>
    );
  }

  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="0 12 64 36"
      aria-hidden="true"
      className={cn("h-6 w-11 shrink-0", className)}
      {...props}
    >
      <path
        fillRule="evenodd"
        d="M14 38 A18 18 0 0 1 50 38 Z M32 24.5 A4.2 4.2 0 1 0 32 32.9 A4.2 4.2 0 1 0 32 24.5 Z"
        fill="var(--brand-accent)"
      />
      <rect
        x="4"
        y="35.5"
        width="56"
        height="8"
        rx="4"
        fill="currentColor"
      />
    </svg>
  );
}
