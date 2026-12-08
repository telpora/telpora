import * as React from "react";
import {
  CaretLeftIcon,
  CaretRightIcon,
  MoonIcon,
  SidebarSimpleIcon,
  SunIcon,
} from "@phosphor-icons/react";
import { cn } from "../lib/cn";
import { TelporaMark } from "./telpora-mark";

export interface NavItem {
  id: string;
  label: string;
  href?: string;
  icon?: React.ReactNode;
  active?: boolean;
  badge?: React.ReactNode;
  onClick?: () => void;
}

export interface NavSection {
  label?: string;
  items: NavItem[];
}

export interface AppShellProps {
  /** Layout chrome: `"floating"` (web consoles, default) or `"native"` (flush docked desktop workbench). */
  variant?: "floating" | "native";
  brandName?: string;
  brandSlot?: React.ReactNode;
  onBrandClick?: () => void;
  navigation: NavSection[];
  /** Signature primary CTA anchored above the sidebar footer (e.g. "New Tunnel"). */
  sidebarCta?: React.ReactNode | ((collapsed: boolean) => React.ReactNode);
  sidebarFooter?: React.ReactNode | ((collapsed: boolean) => React.ReactNode);
  headerActions?: React.ReactNode;
  topBanner?: React.ReactNode;
  theme?: "light" | "dark";
  onToggleTheme?: () => void;
  collapsed?: boolean;
  defaultCollapsed?: boolean;
  onCollapsedChange?: (collapsed: boolean) => void;
  /** Optional borderless desktop titlebar with back/forward history chevrons. */
  desktopTitlebar?: {
    canGoBack?: boolean;
    canGoForward?: boolean;
    onBack?: () => void;
    onForward?: () => void;
    center?: React.ReactNode;
    right?: React.ReactNode;
    /** Adds left clearance for macOS Overlay traffic-light window controls. */
    macosTrafficLights?: boolean;
    /** Enables native window drag region (`data-tauri-drag-region`) on borderless overlay windows. */
    draggable?: boolean;
    /** Optional native-style window controls (Minimize / Maximize / Close) for frameless Win/Linux windows. */
    windowControls?: React.ReactNode;
  };
  renderLink?: (item: NavItem, className: string, content: React.ReactNode) => React.ReactNode;
  className?: string;
  contentClassName?: string;
  children: React.ReactNode;
}

export function AppShell({
  variant = "floating",
  brandName = "telpora",
  brandSlot,
  onBrandClick,
  navigation,
  sidebarCta,
  sidebarFooter,
  headerActions,
  topBanner,
  theme,
  onToggleTheme,
  collapsed: controlledCollapsed,
  defaultCollapsed = false,
  onCollapsedChange,
  desktopTitlebar,
  renderLink,
  className,
  contentClassName,
  children,
}: AppShellProps) {
  const [internalCollapsed, setInternalCollapsed] = React.useState(defaultCollapsed);
  const isCollapsed = controlledCollapsed ?? internalCollapsed;

  const toggleCollapsed = () => {
    const next = !isCollapsed;
    if (controlledCollapsed === undefined) setInternalCollapsed(next);
    onCollapsedChange?.(next);
  };

  const isNative = variant === "native";
  const dragEnabled = desktopTitlebar ? (desktopTitlebar.draggable ?? true) : false;
  const dragProps = dragEnabled ? { "data-tauri-drag-region": true } : {};
  const renderedCta =
    typeof sidebarCta === "function" ? sidebarCta(isCollapsed) : sidebarCta;
  const renderedFooter =
    typeof sidebarFooter === "function" ? sidebarFooter(isCollapsed) : sidebarFooter;

  return (
    <div
      className={cn(
        "flex h-dvh w-full flex-col overflow-hidden text-foreground",
        isNative ? "bg-transparent" : "bg-background",
        className,
      )}
    >
      {/* Desktop Top Bar (44px overlay drag strip on macOS; compact nav toolbar on Windows/Linux) */}
      {desktopTitlebar ? (
        <div
          {...dragProps}
          className={cn(
            "flex shrink-0 items-center select-none",
            dragEnabled ? "h-11" : "h-10",
            isNative
              ? "border-b border-border/50 bg-background/95"
              : "bg-background pr-3 pl-4",
            !isNative && desktopTitlebar.macosTrafficLights && "pl-[84px]",
          )}
        >
          <div
            {...dragProps}
            className={cn(
              "flex h-full shrink-0 items-center gap-0.5 transition-[width] duration-200",
              isNative &&
                (desktopTitlebar.macosTrafficLights
                  ? isCollapsed
                    ? "w-auto bg-transparent pr-2 pl-[78px]"
                    : "w-[220px] justify-end border-r border-border/50 bg-sidebar/75 pr-2 pl-[78px]"
                  : isCollapsed
                    ? "w-[64px] justify-center border-r border-border/50 bg-sidebar/75 pr-0 pl-0"
                    : "w-[220px] justify-between border-r border-border/50 bg-sidebar/75 pr-2 pl-3.5"),
            )}
          >
            {isNative && !desktopTitlebar.macosTrafficLights && !isCollapsed ? (
              <div
                {...dragProps}
                className="flex min-w-0 items-center gap-2 pr-2"
              >
                <TelporaMark className="size-4 shrink-0" />
                <span className="truncate text-[13.5px] font-semibold tracking-tight text-foreground lowercase">
                  {brandName}
                </span>
              </div>
            ) : null}
            <div className="flex items-center gap-0.5">
              <button
                type="button"
                onClick={toggleCollapsed}
                aria-label={isCollapsed ? "Expand sidebar" : "Collapse sidebar"}
                title={isCollapsed ? "Expand sidebar" : "Collapse sidebar"}
                className="flex size-7 items-center justify-center rounded-md text-foreground/60 transition-colors hover:bg-foreground/[0.06] hover:text-foreground"
              >
                <SidebarSimpleIcon size={15} weight={isCollapsed ? "duotone" : "regular"} />
              </button>
              {!isNative || !isCollapsed || desktopTitlebar.macosTrafficLights ? (
                <>
                  <button
                    type="button"
                    disabled={!desktopTitlebar.canGoBack}
                    onClick={desktopTitlebar.onBack}
                    aria-label="Go back"
                    className="flex size-7 items-center justify-center rounded-md text-foreground/60 transition-colors hover:bg-foreground/[0.06] hover:text-foreground disabled:pointer-events-none disabled:opacity-20"
                  >
                    <CaretLeftIcon size={14} weight="bold" />
                  </button>
                  <button
                    type="button"
                    disabled={!desktopTitlebar.canGoForward}
                    onClick={desktopTitlebar.onForward}
                    aria-label="Go forward"
                    className="flex size-7 items-center justify-center rounded-md text-foreground/60 transition-colors hover:bg-foreground/[0.06] hover:text-foreground disabled:pointer-events-none disabled:opacity-20"
                  >
                    <CaretRightIcon size={14} weight="bold" />
                  </button>
                </>
              ) : null}
            </div>
          </div>
          <div
            {...dragProps}
            className={cn(
              "flex h-full flex-1 items-center",
              isNative ? "justify-between px-4" : "justify-center",
            )}
          >
            <div {...dragProps} className="flex min-w-0 items-center">
              {desktopTitlebar.center}
            </div>
            <div className="flex h-7 items-center justify-end gap-1.5">
              {desktopTitlebar.right}
              {onToggleTheme ? (
                <button
                  type="button"
                  onClick={onToggleTheme}
                  aria-label="Toggle color theme"
                  title={theme === "dark" ? "Switch to light theme" : "Switch to dark theme"}
                  className="flex size-7 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground"
                >
                  {theme === "dark" ? <SunIcon size={15} /> : <MoonIcon size={15} />}
                </button>
              ) : null}
              {desktopTitlebar.windowControls}
            </div>
          </div>
        </div>
      ) : null}

      {topBanner}

      <div className="relative flex min-h-0 flex-1 overflow-hidden">
        {/* Sidebar: Floating Rounded Card (web) OR Flush Docked Translucent (native desktop) */}
        <aside
          data-slot="app-sidebar"
          className={cn(
            "flex shrink-0 flex-col overflow-hidden text-sidebar-foreground transition-[width] duration-200",
            isNative
              ? cn(
                  "border-r border-border/50 bg-sidebar/75 select-none",
                  isCollapsed ? "w-[64px]" : "w-[220px]",
                )
              : cn(
                  "ms-3 mb-3 rounded-2xl border border-border/60 bg-card",
                  desktopTitlebar ? "mt-0" : "mt-3",
                  isCollapsed ? "w-[72px]" : "w-[248px]",
                ),
          )}
        >
          {/* Sidebar Header (hidden in native variant when desktopTitlebar is present) */}
          {!isNative || !desktopTitlebar ? (
            <>
              <div
                className={cn(
                  "flex items-center px-4 py-4",
                  isCollapsed
                    ? desktopTitlebar
                      ? "justify-center px-2"
                      : "flex-col gap-2.5 pb-3"
                    : "justify-between",
                )}
              >
                <button
                  type="button"
                  onClick={onBrandClick}
                  className="flex min-w-0 items-center gap-2.5 text-left outline-none"
                >
                  {brandSlot ?? (
                    <>
                      <TelporaMark />
                      {!isCollapsed ? (
                        <span className="truncate text-[15px] font-semibold tracking-tight text-foreground lowercase">
                          {brandName}
                        </span>
                      ) : null}
                    </>
                  )}
                </button>

                {!desktopTitlebar ? (
                  <div
                    className={cn(
                      "flex items-center",
                      isCollapsed ? "flex-col gap-1" : "gap-0.5",
                    )}
                  >
                    {onToggleTheme ? (
                      <button
                        type="button"
                        onClick={onToggleTheme}
                        aria-label="Toggle color theme"
                        title={theme === "dark" ? "Switch to light theme" : "Switch to dark theme"}
                        className="flex size-8 items-center justify-center rounded-xl text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground"
                      >
                        {theme === "dark" ? <SunIcon size={16} /> : <MoonIcon size={16} />}
                      </button>
                    ) : null}
                    <button
                      type="button"
                      onClick={toggleCollapsed}
                      aria-label={isCollapsed ? "Expand sidebar" : "Collapse sidebar"}
                      title={isCollapsed ? "Expand sidebar" : "Collapse sidebar"}
                      className="flex size-8 items-center justify-center rounded-xl text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground"
                    >
                      <SidebarSimpleIcon size={16} />
                    </button>
                  </div>
                ) : null}
              </div>

              <div className="mx-3 h-px bg-border/60" />
            </>
          ) : null}

          {/* Scrollable Navigation Sections */}
          <div className="relative min-h-0 flex-1">
            <nav
              className={cn(
                "h-full overflow-y-auto",
                isNative ? "px-2.5 pt-2.5 pb-4" : "px-3 pt-3 pb-10",
              )}
            >
              {navigation.map((section, sIdx) => (
                <div
                  key={section.label ?? `section-${sIdx}`}
                  className={sIdx > 0 ? (isNative ? "mt-4" : "mt-5") : undefined}
                >
                  {section.label && !isCollapsed ? (
                    <p className="mb-1.5 px-2.5 text-[10.5px] font-semibold tracking-widest text-muted-foreground/60 uppercase">
                      {section.label}
                    </p>
                  ) : null}
                  {isCollapsed && sIdx > 0 ? (
                    <div className="mx-2 my-3 h-px bg-border/60" />
                  ) : null}
                  <div className="space-y-0.5">
                    {section.items.map((item) => {
                      const itemClass = cn(
                        "relative flex w-full items-center font-medium transition-colors",
                        isNative
                          ? cn(
                              "rounded-lg px-2.5 py-1.5 text-[13px]",
                              isCollapsed ? "justify-center px-0" : "gap-2.5",
                              item.active
                                ? "bg-foreground/[0.085] text-foreground"
                                : "text-muted-foreground hover:bg-foreground/[0.045] hover:text-foreground",
                            )
                          : cn(
                              "rounded-xl px-3 py-2 text-[13.5px]",
                              isCollapsed ? "justify-center px-0" : "gap-3",
                              item.active
                                ? "bg-foreground/[0.075] text-foreground"
                                : "text-muted-foreground hover:bg-foreground/[0.04] hover:text-foreground",
                            ),
                      );

                      const content = (
                        <>
                          {item.icon ? (
                            <span
                              className={cn(
                                "flex shrink-0 items-center justify-center [&_svg]:size-[17px]",
                                item.active && "text-foreground dark:text-brand-accent",
                              )}
                            >
                              {item.icon}
                            </span>
                          ) : null}
                          {!isCollapsed ? (
                            <>
                              <span className="flex-1 truncate text-left">
                                {item.label}
                              </span>
                              {item.badge !== undefined && item.badge !== null ? (
                                typeof item.badge === "number" ? (
                                  item.badge > 0 ? (
                                    <span className="shrink-0 font-mono text-xs text-muted-foreground/65 tabular-nums">
                                      {item.badge}
                                    </span>
                                  ) : null
                                ) : (
                                  <span className="shrink-0">{item.badge}</span>
                                )
                              ) : null}
                            </>
                          ) : null}
                        </>
                      );

                      if (renderLink) {
                        return (
                          <React.Fragment key={item.id}>
                            {renderLink(item, itemClass, content)}
                          </React.Fragment>
                        );
                      }

                      if (item.href) {
                        return (
                          <a
                            key={item.id}
                            href={item.href}
                            title={isCollapsed ? item.label : undefined}
                            onClick={item.onClick}
                            className={itemClass}
                          >
                            {content}
                          </a>
                        );
                      }

                      return (
                        <button
                          key={item.id}
                          type="button"
                          title={isCollapsed ? item.label : undefined}
                          onClick={item.onClick}
                          className={itemClass}
                        >
                          {content}
                        </button>
                      );
                    })}
                  </div>
                </div>
              ))}
            </nav>
            {!isNative ? (
              <div className="pointer-events-none absolute inset-x-0 bottom-0 h-10 bg-gradient-to-t from-card to-transparent" />
            ) : null}
          </div>

          {/* Signature Primary CTA above footer */}
          {renderedCta ? (
            <div className={isNative ? "px-2.5 pb-2" : "px-3 pb-2"}>{renderedCta}</div>
          ) : null}

          {/* Footer / Account Section */}
          {renderedFooter ? (
            <div className={isNative ? "border-t border-border/50 px-2.5 py-2.5" : "px-3 pt-1 pb-3.5"}>
              {!isNative ? <div className="mx-1 mb-2.5 h-px bg-border/60" /> : null}
              <div className={isCollapsed ? "flex justify-center" : undefined}>
                {renderedFooter}
              </div>
            </div>
          ) : null}
        </aside>

        {/* Seamless Content Area */}
        {isNative ? (
          <main
            className={cn(
              "flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden bg-background",
              contentClassName,
            )}
          >
            {children}
          </main>
        ) : (
          <main className="min-h-0 min-w-0 flex-1 overflow-y-auto overscroll-y-contain">
            {headerActions ? (
              <div className="mx-auto flex w-full max-w-[1440px] items-center justify-end gap-2 px-6 pt-4 lg:px-8">
                {headerActions}
              </div>
            ) : null}
            <div
              className={cn(
                "mx-auto w-full max-w-[1440px] px-6 py-5 lg:px-8",
                contentClassName,
              )}
            >
              {children}
            </div>
          </main>
        )}
      </div>
    </div>
  );
}
