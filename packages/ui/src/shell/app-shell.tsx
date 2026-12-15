import * as React from "react";
import {
  CaretLeftIcon,
  CaretRightIcon,
  ListIcon,
  MoonIcon,
  SidebarSimpleIcon,
  SunIcon,
  XIcon,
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
  badgeTone?: "neutral" | "accent" | "warning" | "danger";
  onClick?: () => void;
}

export interface NavSection {
  label?: string;
  items: NavItem[];
}

export interface AppShellTopBar {
  /** Content aligned on the left next to the sidebar collapse toggle. */
  left?: React.ReactNode;
  /** Content aligned on the right before the theme toggle (e.g. Quick Connect, User Menu). */
  right?: React.ReactNode;
}

export interface AppShellProps {
  /** Layout chrome: `"floating"` (web consoles, default) or `"native"` (flush docked desktop workbench). */
  variant?: "floating" | "native";
  brandName?: string;
  brandSlot?: React.ReactNode | ((collapsed: boolean) => React.ReactNode);
  onBrandClick?: () => void;
  /** Hides the top brand row in the floating sidebar (ideal when sidebarHeader holds the Workspace Switcher at the very top). */
  hideBrandHeader?: boolean;
  /** Optional sleek top header bar inside the main content column (hosts collapse toggle, theme toggle, user menu). */
  topBar?: AppShellTopBar;
  /** Session storage key used to persist sidebar scroll position across page navigations. */
  sidebarScrollKey?: string;
  /** Optional slot directly beneath the brand header (or at the very top when hideBrandHeader is true). */
  sidebarHeader?: React.ReactNode | ((collapsed: boolean) => React.ReactNode);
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

const NAV_BADGE_TONES = {
  neutral: "rounded-full bg-surface-recessed px-2 py-0.5 text-text-secondary",
  accent: "rounded-full bg-brand-accent-soft px-2 py-0.5 text-foreground dark:text-brand-accent",
  warning: "rounded-full bg-warning-soft px-2 py-0.5 text-warning",
  danger: "rounded-full bg-destructive-soft px-2 py-0.5 text-destructive",
} as const;

export function AppShell({
  variant = "floating",
  brandName = "telpora",
  brandSlot,
  onBrandClick,
  hideBrandHeader = false,
  topBar,
  sidebarScrollKey = "telpora:sidebar-scroll",
  sidebarHeader,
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
  const [mobileOpen, setMobileOpen] = React.useState(false);
  const navRef = React.useRef<HTMLElement | null>(null);
  const isCollapsed = controlledCollapsed ?? internalCollapsed;

  const toggleCollapsed = () => {
    const next = !isCollapsed;
    if (controlledCollapsed === undefined) setInternalCollapsed(next);
    onCollapsedChange?.(next);
  };

  // Persist sidebar scroll position across Inertia navigations & reveal active item on reload.
  const activeKey = React.useMemo(() => {
    for (const sec of navigation) {
      for (const item of sec.items) {
        if (item.active) return item.id;
      }
    }
    return "";
  }, [navigation]);

  React.useLayoutEffect(() => {
    const el = navRef.current;
    if (!el) return;
    try {
      const saved = sessionStorage.getItem(sidebarScrollKey);
      if (saved !== null) {
        const top = Number(saved);
        if (Number.isFinite(top) && top >= 0) {
          el.scrollTop = top;
        }
      }
    } catch {
      // Ignore storage access errors in restricted environments.
    }

    const activeEl = el.querySelector<HTMLElement>('[aria-current="page"]');
    if (activeEl) {
      const navRect = el.getBoundingClientRect();
      const itemRect = activeEl.getBoundingClientRect();
      if (itemRect.top < navRect.top + 8 || itemRect.bottom > navRect.bottom - 8) {
        activeEl.scrollIntoView({ block: "nearest" });
      }
    }
  }, [sidebarScrollKey, activeKey]);

  const handleNavScroll = React.useCallback(() => {
    const el = navRef.current;
    if (!el) return;
    try {
      sessionStorage.setItem(sidebarScrollKey, String(el.scrollTop));
    } catch {
      // Ignore storage errors.
    }
  }, [sidebarScrollKey]);

  const isNative = variant === "native";
  const hasTopBar = !isNative && Boolean(topBar);
  const dragEnabled = desktopTitlebar ? (desktopTitlebar.draggable ?? true) : false;
  const dragProps = dragEnabled ? { "data-tauri-drag-region": true } : {};
  const renderedBrand = (collapsedFlag: boolean) =>
    typeof brandSlot === "function" ? brandSlot(collapsedFlag) : brandSlot;
  const renderedHeader =
    typeof sidebarHeader === "function" ? sidebarHeader(isCollapsed) : sidebarHeader;
  const renderedCta =
    typeof sidebarCta === "function" ? sidebarCta(isCollapsed) : sidebarCta;
  const renderedFooter =
    typeof sidebarFooter === "function" ? sidebarFooter(isCollapsed) : sidebarFooter;

  const renderNavItems = (collapsedFlag: boolean, closeOnMobile = false) =>
    navigation.map((section, sIdx) => (
      <div
        key={section.label ?? `section-${sIdx}`}
        className={sIdx > 0 ? (isNative ? "mt-4" : "mt-3.5") : undefined}
      >
        {section.label && !collapsedFlag ? (
          <p className="mb-1 px-3 text-[10.5px] font-semibold tracking-wider text-text-hint uppercase">
            {section.label}
          </p>
        ) : null}
        {collapsedFlag && sIdx > 0 ? (
          <div className="mx-2 my-2.5 h-px bg-border-subtle" />
        ) : null}
        <div className="space-y-0.5">
          {section.items.map((item) => {
            const badgeTone = item.badgeTone ?? "neutral";
            const itemClass = cn(
              "relative flex w-full items-center rounded-xl font-medium transition-colors",
              isNative
                ? cn(
                    "px-2.5 py-2 text-[13px]",
                    collapsedFlag ? "justify-center px-0" : "gap-2.5",
                    item.active
                      ? "bg-surface-active text-text-heading"
                      : "text-text-secondary hover:bg-surface-hover hover:text-text-title",
                  )
                : cn(
                    "px-3 py-1.5 text-[13.5px]",
                    collapsedFlag ? "justify-center px-0" : "gap-3",
                    item.active
                      ? "bg-surface-active text-text-heading"
                      : "text-text-secondary hover:bg-surface-hover hover:text-text-title",
                  ),
            );

            const content = (
              <>
                {item.icon ? (
                  <span
                    className={cn(
                      "flex shrink-0 items-center justify-center [&_svg]:size-[18px]",
                      item.active && "text-foreground dark:text-brand-accent",
                    )}
                  >
                    {item.icon}
                  </span>
                ) : null}
                {!collapsedFlag ? (
                  <>
                    <span className="flex-1 truncate text-left">{item.label}</span>
                    {item.badge !== undefined && item.badge !== null ? (
                      typeof item.badge === "number" ? (
                        item.badge > 0 ? (
                          <span
                            className={cn(
                              "shrink-0 font-mono text-[11px] font-medium tabular-nums",
                              NAV_BADGE_TONES[badgeTone],
                            )}
                          >
                            {item.badge}
                          </span>
                        ) : null
                      ) : typeof item.badge === "string" ? (
                        <span
                          className={cn(
                            "shrink-0 font-mono text-[10.5px] font-medium",
                            NAV_BADGE_TONES[badgeTone],
                          )}
                        >
                          {item.badge}
                        </span>
                      ) : (
                        <span className="shrink-0">{item.badge}</span>
                      )
                    ) : null}
                  </>
                ) : item.badge && (badgeTone === "danger" || badgeTone === "warning") ? (
                  <span
                    aria-hidden="true"
                    className={cn(
                      "absolute top-1.5 right-2 size-1.5 rounded-full",
                      badgeTone === "danger" ? "bg-destructive" : "bg-warning",
                    )}
                  />
                ) : null}
              </>
            );

            const wrapClick = (fn?: () => void) => () => {
              if (closeOnMobile) setMobileOpen(false);
              fn?.();
            };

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
                  aria-current={item.active ? "page" : undefined}
                  title={collapsedFlag ? item.label : undefined}
                  onClick={wrapClick(item.onClick)}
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
                aria-current={item.active ? "page" : undefined}
                title={collapsedFlag ? item.label : undefined}
                onClick={wrapClick(item.onClick)}
                className={itemClass}
              >
                {content}
              </button>
            );
          })}
        </div>
      </div>
    ));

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
            isNative ? "bg-background/95" : "bg-background pr-3 pl-4",
            !isNative && desktopTitlebar.macosTrafficLights && "pl-[84px]",
          )}
        >
          <div
            {...dragProps}
            className={cn(
              "flex h-full shrink-0 items-center gap-0.5 transition-[width] duration-200",
              isNative
                ? desktopTitlebar.macosTrafficLights
                  ? isCollapsed
                    ? "w-auto bg-transparent pr-2 pl-[78px]"
                    : "w-[220px] justify-end border-r border-border-subtle bg-sidebar/75 pr-2.5 pl-[78px]"
                  : isCollapsed
                    ? "w-[64px] justify-center border-r border-border-subtle bg-sidebar/75 pr-0 pl-0"
                    : "w-[220px] justify-between border-r border-border-subtle bg-sidebar/75 pr-2.5 pl-4"
                : undefined,
            )}
          >
            {isNative && !desktopTitlebar.macosTrafficLights && !isCollapsed ? (
              <div {...dragProps} className="flex min-w-0 items-center gap-2 pr-2">
                <TelporaMark className="size-4 shrink-0" />
                <span className="truncate text-sm font-semibold tracking-tight text-foreground lowercase">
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
                className="flex size-7 items-center justify-center rounded-lg text-text-secondary transition-colors hover:bg-surface-hover hover:text-foreground"
              >
                <SidebarSimpleIcon size={16} weight={isCollapsed ? "duotone" : "regular"} />
              </button>
              {!isNative || !isCollapsed || desktopTitlebar.macosTrafficLights ? (
                <>
                  <button
                    type="button"
                    disabled={!desktopTitlebar.canGoBack}
                    onClick={desktopTitlebar.onBack}
                    aria-label="Go back"
                    className="flex size-7 items-center justify-center rounded-lg text-text-secondary transition-colors hover:bg-surface-hover hover:text-foreground disabled:pointer-events-none disabled:opacity-20"
                  >
                    <CaretLeftIcon size={14} weight="bold" />
                  </button>
                  <button
                    type="button"
                    disabled={!desktopTitlebar.canGoForward}
                    onClick={desktopTitlebar.onForward}
                    aria-label="Go forward"
                    className="flex size-7 items-center justify-center rounded-lg text-text-secondary transition-colors hover:bg-surface-hover hover:text-foreground disabled:pointer-events-none disabled:opacity-20"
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
              "flex h-full flex-1 items-center border-b border-border-subtle",
              isNative ? "justify-between px-4" : "justify-center border-transparent",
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
                  className="flex size-7 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground"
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

      {/* Mobile Top Bar for floating web layouts without custom topBar (< md) */}
      {!isNative && !hasTopBar ? (
        <header className="flex shrink-0 items-center justify-between gap-3 border-b border-border-subtle bg-card px-4 py-2.5 md:hidden">
          <div className="flex min-w-0 items-center gap-2.5">
            <button
              type="button"
              onClick={() => setMobileOpen(true)}
              aria-label="Open navigation menu"
              className="flex size-9 shrink-0 items-center justify-center rounded-xl text-text-secondary transition-colors hover:bg-surface-hover hover:text-foreground"
            >
              <ListIcon size={19} />
            </button>
            <button
              type="button"
              onClick={onBrandClick}
              className="flex min-w-0 items-center gap-2 text-left outline-none"
            >
              {renderedBrand(false) ?? (
                <>
                  <TelporaMark />
                  <span className="truncate text-[16px] font-semibold tracking-tight text-text-heading lowercase">
                    {brandName}
                  </span>
                </>
              )}
            </button>
          </div>

          <div className="flex shrink-0 items-center gap-1">
            {onToggleTheme ? (
              <button
                type="button"
                onClick={onToggleTheme}
                aria-label="Toggle color theme"
                className="flex size-9 items-center justify-center rounded-xl text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground"
              >
                {theme === "dark" ? <SunIcon size={17} /> : <MoonIcon size={17} />}
              </button>
            ) : null}
          </div>
        </header>
      ) : null}

      {/* Mobile Slide-Over Drawer for floating web layouts (< md) */}
      {!isNative && mobileOpen ? (
        <div className="fixed inset-0 z-50 flex md:hidden">
          <div
            aria-hidden="true"
            onClick={() => setMobileOpen(false)}
            className="fixed inset-0 bg-black/45 backdrop-blur-[2px]"
          />
          <aside className="relative z-10 m-3 flex w-[276px] max-w-[calc(100vw-24px)] flex-col overflow-hidden rounded-2xl bg-card text-sidebar-foreground shadow-2xl">
            <div className="flex items-center justify-between gap-2 px-3.5 py-3">
              {hideBrandHeader && sidebarHeader ? (
                <div className="min-w-0 flex-1">
                  {typeof sidebarHeader === "function" ? sidebarHeader(false) : sidebarHeader}
                </div>
              ) : (
                <button
                  type="button"
                  onClick={() => {
                    setMobileOpen(false);
                    onBrandClick?.();
                  }}
                  className="flex min-w-0 items-center gap-2.5 text-left outline-none"
                >
                  {renderedBrand(false) ?? (
                    <>
                      <TelporaMark />
                      <span className="truncate text-[16px] font-semibold tracking-tight text-text-heading lowercase">
                        {brandName}
                      </span>
                    </>
                  )}
                </button>
              )}
              <button
                type="button"
                onClick={() => setMobileOpen(false)}
                aria-label="Close navigation menu"
                className="flex size-8 shrink-0 items-center justify-center rounded-xl text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground"
              >
                <XIcon size={17} />
              </button>
            </div>
            <div className="mx-3 h-px bg-border-subtle" />
            {!hideBrandHeader && sidebarHeader ? (
              <div className="shrink-0 px-3 pt-3">
                {typeof sidebarHeader === "function" ? sidebarHeader(false) : sidebarHeader}
              </div>
            ) : null}
            <div
              className="min-h-0 flex-1 overflow-y-auto px-3 py-3"
              onClick={() => setMobileOpen(false)}
            >
              {renderNavItems(false, true)}
            </div>
            {sidebarCta ? (
              <div className="px-3 pb-2.5" onClick={() => setMobileOpen(false)}>
                {typeof sidebarCta === "function" ? sidebarCta(false) : sidebarCta}
              </div>
            ) : null}
            {sidebarFooter ? (
              <div className="px-3 pt-1 pb-3">
                <div className="mx-1 mb-2.5 h-px bg-border-subtle" />
                {typeof sidebarFooter === "function" ? sidebarFooter(false) : sidebarFooter}
              </div>
            ) : null}
          </aside>
        </div>
      ) : null}

      <div className="relative flex min-h-0 flex-1 overflow-hidden">
        {/* Sidebar: Floating Rounded-2xl Card (web, hidden on < md) OR Flush Docked Translucent (native desktop) */}
        <div
          className={cn(
            "relative shrink-0",
            isNative
              ? "flex"
              : cn("hidden md:flex ms-3 mb-3", desktopTitlebar ? "mt-0" : "mt-3"),
          )}
        >
          <aside
            data-slot="app-sidebar"
            className={cn(
              "flex h-full flex-col overflow-hidden text-sidebar-foreground transition-[width] duration-200",
              isNative
                ? cn(
                    "border-r border-border-subtle bg-sidebar/75 select-none",
                    isCollapsed ? "w-[64px]" : "w-[220px]",
                  )
                : cn(
                    "rounded-2xl bg-card",
                    isCollapsed ? "w-[72px]" : "w-[252px]",
                  ),
            )}
          >
            {/* Sidebar Brand Header (hidden in native mode w/ titlebar OR when hideBrandHeader is true) */}
            {(!isNative || !desktopTitlebar) && !hideBrandHeader ? (
              <>
                <div
                  className={cn(
                    "flex items-center px-4 py-3.5",
                    isCollapsed
                      ? desktopTitlebar || hasTopBar || !onToggleTheme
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
                    {renderedBrand(isCollapsed) ?? (
                      <>
                        <TelporaMark />
                        {!isCollapsed ? (
                          <span className="truncate text-[16px] font-semibold tracking-tight text-text-heading lowercase">
                            {brandName}
                          </span>
                        ) : null}
                      </>
                    )}
                  </button>

                  {!desktopTitlebar && !hasTopBar && onToggleTheme ? (
                    <button
                      type="button"
                      onClick={onToggleTheme}
                      aria-label="Toggle color theme"
                      title={theme === "dark" ? "Switch to light theme" : "Switch to dark theme"}
                      className="flex size-8 items-center justify-center rounded-xl text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground"
                    >
                      {theme === "dark" ? <SunIcon size={17} /> : <MoonIcon size={17} />}
                    </button>
                  ) : null}
                </div>

                <div className="mx-3 h-px bg-border-subtle" />
              </>
            ) : null}

            {/* Optional Workspace Switcher / Context Header Slot */}
            {renderedHeader ? (
              <>
                <div className={cn("shrink-0", isNative ? "px-2.5 pt-2.5" : "px-3 pt-3 pb-2.5")}>
                  {renderedHeader}
                </div>
                {hideBrandHeader ? <div className="mx-3 h-px bg-border-subtle" /> : null}
              </>
            ) : null}

          {/* Scrollable Navigation Sections with scroll-position persistence & subtle bottom fade */}
          <div className="relative min-h-0 flex-1">
            <nav
              ref={navRef}
              onScroll={handleNavScroll}
              className={cn(
                "h-full overflow-y-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden",
                isNative ? "px-2.5 pt-2.5 pb-6" : "px-3 pt-2.5 pb-8",
              )}
            >
              {renderNavItems(isCollapsed)}
            </nav>
            {!isNative ? (
              <div className="pointer-events-none absolute inset-x-0 bottom-0 h-8 bg-gradient-to-t from-card to-transparent" />
            ) : null}
          </div>

          {/* Signature Primary CTA above footer */}
          {renderedCta ? (
            <div className={isNative ? "px-2.5 pb-2.5" : "px-3 pb-2.5"}>{renderedCta}</div>
          ) : null}

          {/* Footer / Account Section */}
          {renderedFooter ? (
            <div
              className={
                isNative ? "border-t border-border-subtle px-2.5 py-2.5" : "px-3 pt-1 pb-3"
              }
            >
              {!isNative ? <div className="mx-1 mb-2.5 h-px bg-border-subtle" /> : null}
              <div className={isCollapsed ? "flex justify-center" : undefined}>
                {renderedFooter}
              </div>
            </div>
          ) : null}
          </aside>

          {/* Sleek edge rail collapse / expand handle (web layout without topBar) */}
          {!isNative && !desktopTitlebar && !hasTopBar ? (
            <button
              type="button"
              onClick={toggleCollapsed}
              aria-label={isCollapsed ? "Expand sidebar" : "Collapse sidebar"}
              title={isCollapsed ? "Expand sidebar" : "Collapse sidebar"}
              className={cn(
                "group/rail absolute inset-y-4 -right-2.5 z-20 flex w-3.5 items-center justify-center focus-visible:outline-none",
                isCollapsed ? "cursor-e-resize" : "cursor-w-resize",
              )}
            >
              <span
                aria-hidden="true"
                className="h-9 w-1 rounded-full bg-border transition-all duration-150 group-hover/rail:h-14 group-hover/rail:w-1.5 group-hover/rail:bg-text-muted group-focus-visible/rail:h-14 group-focus-visible/rail:w-1.5 group-focus-visible/rail:bg-ring"
              />
            </button>
          ) : null}
        </div>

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
          <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
            {hasTopBar ? (
              <header className="flex h-14 shrink-0 items-center justify-between gap-3 border-b border-border-subtle bg-background/90 px-4 backdrop-blur-md sm:px-6 lg:px-8">
                <div className="flex min-w-0 items-center gap-2">
                  {/* Mobile drawer trigger */}
                  <button
                    type="button"
                    onClick={() => setMobileOpen(true)}
                    aria-label="Open navigation menu"
                    className="flex size-8 shrink-0 items-center justify-center rounded-xl text-text-secondary transition-colors hover:bg-surface-hover hover:text-foreground md:hidden"
                  >
                    <ListIcon size={18} />
                  </button>
                  {/* Desktop sidebar collapse trigger */}
                  <button
                    type="button"
                    onClick={toggleCollapsed}
                    aria-label={isCollapsed ? "Expand sidebar" : "Collapse sidebar"}
                    title={isCollapsed ? "Expand sidebar" : "Collapse sidebar"}
                    className="hidden size-8 shrink-0 items-center justify-center rounded-xl text-text-secondary transition-colors hover:bg-surface-hover hover:text-foreground md:flex"
                  >
                    <SidebarSimpleIcon size={17} weight={isCollapsed ? "duotone" : "regular"} />
                  </button>
                  {topBar?.left}
                </div>

                <div className="flex shrink-0 items-center gap-2">
                  {topBar?.right}
                  {onToggleTheme ? (
                    <button
                      type="button"
                      onClick={onToggleTheme}
                      aria-label="Toggle color theme"
                      title={theme === "dark" ? "Switch to light theme" : "Switch to dark theme"}
                      className="flex size-8 items-center justify-center rounded-xl text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground"
                    >
                      {theme === "dark" ? <SunIcon size={16} /> : <MoonIcon size={16} />}
                    </button>
                  ) : null}
                </div>
              </header>
            ) : null}

            <main className="min-h-0 min-w-0 flex-1 overflow-y-auto overscroll-y-contain">
              {headerActions ? (
                <div className="mx-auto flex w-full max-w-[1440px] items-center justify-end gap-2 px-6 pt-5 lg:px-8">
                  {headerActions}
                </div>
              ) : null}
              <div
                className={cn(
                  "mx-auto w-full max-w-[1440px] px-5 py-6 sm:px-6 lg:px-8",
                  contentClassName,
                )}
              >
                {children}
              </div>
            </main>
          </div>
        )}
      </div>
    </div>
  );
}
