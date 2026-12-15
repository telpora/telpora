import * as React from "react";
import { cn } from "../lib/cn";

export type IllustrationName =
  | "tunnels"
  | "domains"
  | "tcp"
  | "policies"
  | "previews"
  | "inbox"
  | "traces"
  | "stacks"
  | "tokens"
  | "billing"
  | "audit"
  | "fleet"
  | "abuse"
  | "devices"
  | "welcome";

export interface FeatureIllustrationProps {
  name: IllustrationName;
  size?: "sm" | "md" | "lg";
  className?: string;
}

const SIZE_MAP = {
  sm: "w-14", // 56px — inline plan cards
  md: "w-16", // 64px — compact empty states
  lg: "w-20", // 80px — full first-run / empty states
} as const;

/**
 * Bespoke monochrome + single-brand-accent geometric SVG artwork (80x64 viewBox).
 * Use ONLY on true zero-resource onboarding/empty states and inline feature/plan headers —
 * never on zero-match search/filter results.
 */
export function FeatureIllustration({
  name,
  size = "lg",
  className,
}: FeatureIllustrationProps) {
  return (
    <svg
      data-illustration={name}
      width={80}
      height={64}
      viewBox="0 0 80 64"
      fill="none"
      aria-hidden="true"
      className={cn("h-auto shrink-0 select-none", SIZE_MAP[size], className)}
    >
      {renderArtwork(name)}
    </svg>
  );
}

function renderArtwork(name: IllustrationName): React.ReactNode {
  const ink = "var(--illustration-ink)";
  const soft = "var(--illustration-soft)";
  const surface = "var(--illustration-surface)";
  const accent = "var(--illustration-accent)";
  const cutout = "var(--illustration-cutout)";

  switch (name) {
    case "tunnels":
      return (
        <>
          <rect x="6" y="14" width="24" height="36" rx="7" fill={surface} />
          <rect x="11" y="21" width="14" height="4" rx="2" fill={soft} />
          <rect x="11" y="29" width="10" height="4" rx="2" fill={soft} opacity="0.55" />
          <rect x="50" y="14" width="24" height="36" rx="7" fill={ink} />
          <rect x="56" y="22" width="12" height="3.5" rx="1.75" fill={cutout} opacity="0.85" />
          <rect x="56" y="29" width="8" height="3.5" rx="1.75" fill={cutout} opacity="0.45" />
          <rect x="28" y="28" width="24" height="8" rx="4" fill={soft} opacity="0.35" />
          <circle cx="40" cy="32" r="5.5" fill={accent} />
          <circle cx="40" cy="32" r="2" fill="#101010" />
        </>
      );

    case "domains":
      return (
        <>
          <circle cx="38" cy="33" r="21" fill={surface} />
          <circle cx="38" cy="33" r="15" fill={ink} />
          <ellipse cx="38" cy="33" rx="7.5" ry="15" stroke={cutout} strokeWidth="2.2" />
          <line x1="23" y1="33" x2="53" y2="33" stroke={cutout} strokeWidth="2.2" />
          <line x1="25.5" y1="25" x2="50.5" y2="25" stroke={cutout} strokeWidth="1.6" opacity="0.55" />
          <line x1="25.5" y1="41" x2="50.5" y2="41" stroke={cutout} strokeWidth="1.6" opacity="0.55" />
          <circle cx="57" cy="20" r="8" fill={accent} />
          <path
            d="M53.5 20.2L56 22.6L60.8 17.6"
            stroke="#101010"
            strokeWidth="2.2"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </>
      );

    case "tcp":
      return (
        <>
          <rect x="10" y="12" width="60" height="40" rx="10" fill={surface} />
          <rect x="16" y="18" width="48" height="28" rx="7" fill={ink} />
          <path
            d="M24 27L30 32L24 37"
            stroke={cutout}
            strokeWidth="2.5"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
          <rect x="35" y="34.5" width="14" height="2.8" rx="1.4" fill={cutout} opacity="0.7" />
          <circle cx="57" cy="24" r="4" fill={accent} />
        </>
      );

    case "policies":
      return (
        <>
          <path
            d="M40 8L62 16V32C62 45 52.4 53.6 40 58C27.6 53.6 18 45 18 32V16L40 8Z"
            fill={surface}
          />
          <path
            d="M40 13.5L56 19.5V31.5C56 41.2 48.8 47.9 40 51.5C31.2 47.9 24 41.2 24 31.5V19.5L40 13.5Z"
            fill={ink}
          />
          <circle cx="40" cy="31" r="7" fill={accent} />
          <path
            d="M37 31.2L39.2 33.4L43.4 28.8"
            stroke="#101010"
            strokeWidth="2.2"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </>
      );

    case "previews":
      return (
        <>
          <rect x="10" y="12" width="60" height="40" rx="10" fill={surface} />
          <rect x="10" y="12" width="60" height="12" rx="10" fill={soft} opacity="0.32" />
          <circle cx="19" cy="18" r="2" fill={ink} opacity="0.55" />
          <circle cx="25" cy="18" r="2" fill={ink} opacity="0.35" />
          <rect x="18" y="30" width="28" height="14" rx="5" fill={ink} />
          <rect x="50" y="30" width="12" height="6" rx="3" fill={soft} opacity="0.6" />
          <rect x="50" y="38" width="12" height="6" rx="3" fill={accent} />
        </>
      );

    case "inbox":
      return (
        <>
          <rect x="12" y="14" width="56" height="38" rx="10" fill={surface} />
          <path
            d="M16 34H30L33 40H47L50 34H64V44C64 47.3 61.3 50 58 50H22C18.7 50 16 47.3 16 44V34Z"
            fill={ink}
          />
          <rect x="26" y="21" width="28" height="4" rx="2" fill={soft} opacity="0.65" />
          <rect x="31" y="28" width="18" height="3.5" rx="1.75" fill={soft} opacity="0.4" />
          <circle cx="62" cy="17" r="6.5" fill={accent} />
        </>
      );

    case "traces":
      return (
        <>
          <rect x="8" y="12" width="64" height="11" rx="5.5" fill={surface} />
          <rect x="8" y="27" width="64" height="11" rx="5.5" fill={ink} />
          <rect x="8" y="42" width="64" height="11" rx="5.5" fill={surface} />
          <rect x="15" y="15.5" width="14" height="4" rx="2" fill={soft} opacity="0.6" />
          <rect x="15" y="30.5" width="18" height="4" rx="2" fill={accent} />
          <rect x="38" y="30.5" width="22" height="4" rx="2" fill={cutout} opacity="0.7" />
          <rect x="15" y="45.5" width="24" height="4" rx="2" fill={soft} opacity="0.45" />
        </>
      );

    case "stacks":
      return (
        <>
          <rect x="14" y="38" width="52" height="14" rx="6" fill={surface} />
          <rect x="18" y="25" width="44" height="14" rx="6" fill={soft} opacity="0.55" />
          <rect x="22" y="12" width="36" height="15" rx="6" fill={ink} />
          <rect x="29" y="18" width="14" height="3.5" rx="1.75" fill={cutout} opacity="0.8" />
          <circle cx="51" cy="19.5" r="3" fill={accent} />
        </>
      );

    case "tokens":
      return (
        <>
          <rect x="10" y="18" width="60" height="28" rx="9" fill={surface} />
          <circle cx="28" cy="32" r="9.5" fill={ink} />
          <circle cx="28" cy="32" r="3.5" fill={cutout} />
          <rect x="36" y="29" width="24" height="6" rx="3" fill={ink} />
          <rect x="49" y="34" width="4" height="5" rx="1.5" fill={ink} />
          <rect x="55" y="34" width="4" height="7" rx="1.5" fill={accent} />
        </>
      );

    case "billing":
      return (
        <>
          <rect x="12" y="14" width="56" height="36" rx="10" fill={ink} />
          <rect x="12" y="22" width="56" height="6" fill={cutout} opacity="0.22" />
          <rect x="20" y="35" width="16" height="4.5" rx="2.25" fill={cutout} opacity="0.75" />
          <rect x="20" y="42" width="10" height="3" rx="1.5" fill={cutout} opacity="0.4" />
          <rect x="49" y="34" width="12" height="9" rx="3" fill={accent} />
        </>
      );

    case "audit":
      return (
        <>
          <rect x="18" y="8" width="44" height="48" rx="9" fill={surface} />
          <rect x="25" y="16" width="16" height="4" rx="2" fill={ink} />
          <rect x="25" y="25" width="30" height="3.5" rx="1.75" fill={soft} opacity="0.65" />
          <rect x="25" y="33" width="24" height="3.5" rx="1.75" fill={soft} opacity="0.5" />
          <rect x="25" y="41" width="20" height="3.5" rx="1.75" fill={soft} opacity="0.38" />
          <circle cx="57" cy="45" r="7.5" fill={ink} />
          <circle cx="57" cy="45" r="3.2" fill={accent} />
        </>
      );

    case "fleet":
      return (
        <>
          <line x1="23" y1="22" x2="57" y2="22" stroke={soft} strokeWidth="2" opacity="0.45" />
          <line x1="23" y1="22" x2="40" y2="46" stroke={soft} strokeWidth="2" opacity="0.45" />
          <line x1="57" y1="22" x2="40" y2="46" stroke={soft} strokeWidth="2" opacity="0.45" />
          <rect x="12" y="13" width="20" height="18" rx="6" fill={ink} />
          <rect x="48" y="13" width="20" height="18" rx="6" fill={surface} />
          <rect x="30" y="37" width="20" height="18" rx="6" fill={ink} />
          <circle cx="22" cy="22" r="3.5" fill={accent} />
          <circle cx="58" cy="22" r="3" fill={soft} />
          <circle cx="40" cy="46" r="3" fill={cutout} opacity="0.8" />
        </>
      );

    case "abuse":
      return (
        <>
          <circle cx="40" cy="32" r="21" fill={surface} />
          <circle cx="40" cy="32" r="14" fill={ink} />
          <path
            d="M34 32.5L38.2 36.5L46.5 27.8"
            stroke={accent}
            strokeWidth="3"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </>
      );

    case "devices":
      return (
        <>
          <rect x="10" y="14" width="44" height="30" rx="7" fill={ink} />
          <rect x="15" y="19" width="34" height="20" rx="4" fill={cutout} opacity="0.16" />
          <rect x="6" y="46" width="52" height="4" rx="2" fill={soft} opacity="0.5" />
          <rect x="48" y="24" width="22" height="30" rx="6" fill={surface} />
          <rect x="52" y="29" width="14" height="16" rx="3" fill={ink} />
          <circle cx="59" cy="49" r="2.2" fill={accent} />
        </>
      );

    case "welcome":
    default:
      return (
        <>
          <rect x="8" y="16" width="24" height="24" rx="8" fill={surface} transform="rotate(-7 8 16)" />
          <rect x="46" y="18" width="24" height="24" rx="8" fill={surface} transform="rotate(8 46 18)" />
          <rect x="26" y="12" width="28" height="34" rx="9" fill={ink} />
          <rect x="33" y="20" width="14" height="4" rx="2" fill={cutout} opacity="0.8" />
          <rect x="33" y="28" width="10" height="3.5" rx="1.75" fill={cutout} opacity="0.45" />
          <circle cx="51" cy="43" r="7" fill={accent} />
          <path
            d="M48 43H54M51 40V46"
            stroke="#101010"
            strokeWidth="2.1"
            strokeLinecap="round"
          />
        </>
      );
  }
}
