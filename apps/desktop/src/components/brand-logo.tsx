import { CodeIcon, RobotIcon } from "@phosphor-icons/react";
import { cn } from "@telpora/ui";

import anthropicDark from "../assets/brands/anthropic-dark.svg";
import anthropicLight from "../assets/brands/anthropic-light.svg";
import claudeCodeSvg from "../assets/brands/claude-code.svg";
import claudeSvg from "../assets/brands/claude.svg";
import clerkDark from "../assets/brands/clerk-dark.svg";
import clerkLight from "../assets/brands/clerk-light.svg";
import codexDark from "../assets/brands/codex-dark.svg";
import codexLight from "../assets/brands/codex-light.svg";
import cursorDark from "../assets/brands/cursor-dark.svg";
import cursorLight from "../assets/brands/cursor-light.svg";
import dodoSvg from "../assets/brands/dodo.svg";
import geminiSvg from "../assets/brands/gemini.svg";
import githubDark from "../assets/brands/github-dark.svg";
import githubLight from "../assets/brands/github-light.svg";
import linearSvg from "../assets/brands/linear.svg";
import ollamaDark from "../assets/brands/ollama-dark.svg";
import ollamaLight from "../assets/brands/ollama-light.svg";
import openaiDark from "../assets/brands/openai-dark.svg";
import openaiLight from "../assets/brands/openai-light.svg";
import paddleSvg from "../assets/brands/paddle.svg";
import polarDark from "../assets/brands/polar-dark.svg";
import polarLight from "../assets/brands/polar-light.svg";
import resendDark from "../assets/brands/resend-dark.svg";
import resendLight from "../assets/brands/resend-light.svg";
import shopifySvg from "../assets/brands/shopify.svg";
import slackSvg from "../assets/brands/slack.svg";
import stripeSvg from "../assets/brands/stripe.svg";
import twilioSvg from "../assets/brands/twilio.svg";
import vscodeSvg from "../assets/brands/vscode.svg";
import windsurfDark from "../assets/brands/windsurf-dark.svg";
import windsurfLight from "../assets/brands/windsurf-light.svg";
import zedDark from "../assets/brands/zed-dark.svg";
import zedLight from "../assets/brands/zed-light.svg";

interface BrandAsset {
  light: string;
  dark?: string;
}

const BRAND_ASSETS: Record<string, BrandAsset> = {
  "claude-code": { light: claudeCodeSvg },
  claude_code: { light: claudeCodeSvg },
  "claude-desktop": { light: claudeSvg },
  claude_desktop: { light: claudeSvg },
  claude: { light: claudeSvg },
  cursor: { light: cursorLight, dark: cursorDark },
  windsurf: { light: windsurfLight, dark: windsurfDark },
  vscode: { light: vscodeSvg },
  codex: { light: codexLight, dark: codexDark },
  zed: { light: zedLight, dark: zedDark },
  openai: { light: openaiLight, dark: openaiDark },
  anthropic: { light: anthropicLight, dark: anthropicDark },
  gemini: { light: geminiSvg },
  ollama: { light: ollamaLight, dark: ollamaDark },
  openai_compatible: { light: ollamaLight, dark: ollamaDark },
  stripe: { light: stripeSvg },
  github: { light: githubLight, dark: githubDark },
  polar: { light: polarLight, dark: polarDark },
  dodo: { light: dodoSvg },
  shopify: { light: shopifySvg },
  slack: { light: slackSvg },
  twilio: { light: twilioSvg },
  clerk: { light: clerkLight, dark: clerkDark },
  linear: { light: linearSvg },
  paddle: { light: paddleSvg },
  resend: { light: resendLight, dark: resendDark },
};

export interface BrandLogoProps {
  name: string;
  className?: string;
  fallback?: "robot" | "code";
}

export function BrandLogo({ name, className = "size-4", fallback = "code" }: BrandLogoProps) {
  const key = name.trim().toLowerCase();

  if (key === "mcp") {
    return (
      <svg
        fill="currentColor"
        fillRule="evenodd"
        viewBox="0 0 24 24"
        aria-hidden="true"
        className={cn("shrink-0", className)}
      >
        <path d="M15.688 2.343a2.588 2.588 0 00-3.61 0l-9.626 9.44a.863.863 0 01-1.203 0 .823.823 0 010-1.18l9.626-9.44a4.313 4.313 0 016.016 0 4.116 4.116 0 011.204 3.54 4.3 4.3 0 013.609 1.18l.05.05a4.115 4.115 0 010 5.9l-8.706 8.537a.274.274 0 000 .393l1.788 1.754a.823.823 0 010 1.18.863.863 0 01-1.203 0l-1.788-1.753a1.92 1.92 0 010-2.754l8.706-8.538a2.47 2.47 0 000-3.54l-.05-.049a2.588 2.588 0 00-3.607-.003l-7.172 7.034-.002.002-.098.097a.863.863 0 01-1.204 0 .823.823 0 010-1.18l7.273-7.133a2.47 2.47 0 00-.003-3.537z" />
        <path d="M14.485 4.703a.823.823 0 000-1.18.863.863 0 00-1.204 0l-7.119 6.982a4.115 4.115 0 000 5.9 4.314 4.314 0 006.016 0l7.12-6.982a.823.823 0 000-1.18.863.863 0 00-1.204 0l-7.119 6.982a2.588 2.588 0 01-3.61 0 2.47 2.47 0 010-3.54l7.12-6.982z" />
      </svg>
    );
  }

  const asset = BRAND_ASSETS[key];

  if (!asset) {
    return fallback === "robot" ? (
      <RobotIcon className={cn("shrink-0 text-text-muted", className)} weight="duotone" />
    ) : (
      <CodeIcon className={cn("shrink-0 text-text-muted", className)} weight="duotone" />
    );
  }

  if (asset.dark) {
    return (
      <span className={cn("inline-flex shrink-0 items-center justify-center", className)}>
        <img
          src={asset.light}
          alt=""
          aria-hidden="true"
          className="size-full object-contain dark:hidden"
        />
        <img
          src={asset.dark}
          alt=""
          aria-hidden="true"
          className="hidden size-full object-contain dark:block"
        />
      </span>
    );
  }

  return (
    <img
      src={asset.light}
      alt=""
      aria-hidden="true"
      className={cn("shrink-0 object-contain", className)}
    />
  );
}
