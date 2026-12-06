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
  brandName?: string;
  brandSlot?: React.ReactNode;
  navigation: NavSection[];
  sidebarFooter?: React.ReactNode;
  headerActions?: React.ReactNode;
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
  };
  renderLink?: (item: NavItem, className: string, content: React.ReactNode) => React.ReactNode;
  className?: string;
  children: React.ReactNode;
}

export function AppShell({
  brandName = "telpora",
  brandSlot,
  navigation,
  sidebarFooter,
  headerActions,
  theme,
  onToggleTheme,
  collapsed: controlledCollapsed,
  defaultCollapsed = false,
  onCollapsedChange,
  desktopTitlebar,
  renderLink,
  className,
  children,
}: AppShellProps) {
  const [internalCollapsed, setInternalCollapsed] = React.useState(defaultCollapsed);
  const isCollapsed = controlledCollapsed ?? internalCollapsed;

  const toggleCollapsed = () => {
    const next = !isCollapsed;
    if (controlledCollapsed === undefined) setInternalCollapsed(next);
    onCollapsedChange?.(next);
  };

  return (
    <div
      className={cn(
        "flex h-screen w-full flex-col overflow-hidden bg-background text-foreground",
        className,
      )}
    >
      {desktopTitlebar ? (
        <div
          data-tauri-drag-region
          className="flex h-10 shrink-0 items-center justify-between px-4 select-none"
        >
          <div className="flex items-center gap-1">
            <button
              type="button"
              disabled={!desktopTitlebar.canGoBack}
              onClick={desktopTitlebar.onBack}
              aria-label="Go back"
              className="flex size-7 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:opacity-35"
            >
              <CaretLeftIcon size={15} />
            </button>
            <button
              type="button"
              disabled={!desktopTitlebar.canGoForward}
              onClick={desktopTitlebar.onForward}
              aria-label="Go forward"
              className="flex size-7 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:opacity-35"
            >
              <CaretRightIcon size={15} />
            </button>
          </div>
          {desktopTitlebar.center ? (
            <div className="text-xs font-medium text-muted-foreground">
              {desktopTitlebar.center}
            </div>
          ) : null}
          <div className="w-14" />
        </div>
      ) : null}

      <div className="flex min-h-0 flex-1 gap-3 p-3">
        <aside
          className={cn(
            "flex shrink-0 flex-col rounded-2xl border border-border/60 bg-sidebar text-sidebar-foreground transition-[width] duration-200",
            isCollapsed ? "w-[72px]" : "w-[248px]",
          )}
        >
          <div
            className={cn(
              "flex h-14 items-center px-3",
              isCollapsed ? "justify-center" : "justify-between",
            )}
          >
            <div className="flex items-center gap-2 overflow-hidden">
              {brandSlot ?? (
                <>
                  <TelporaMark />
                  {!isCollapsed ? (
                    <span className="truncate text-base font-semibold tracking-tight lowercase">
                      {brandName}
                    </span>
                  ) : null}
                </>
              )}
            </div>
            {!isCollapsed ? (
              <div className="flex items-center gap-0.5">
                {onToggleTheme ? (
                  <button
                    type="button"
                    onClick={onToggleTheme}
                    aria-label="Toggle color theme"
                    className="flex size-7 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-sidebar-accent hover:text-sidebar-accent-foreground"
                  >
                    {theme === "dark" ? <SunIcon size={16} /> : <MoonIcon size={16} />}
                  </button>
                ) : null}
                <button
                  type="button"
                  onClick={toggleCollapsed}
                  aria-label="Collapse sidebar"
                  className="flex size-7 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-sidebar-accent hover:text-sidebar-accent-foreground"
                >
                  <SidebarSimpleIcon size={16} />
                </button>
              </div>
            ) : null}
          </div>

          <nav className="flex-1 space-y-5 overflow-y-auto px-2.5 py-2">
            {navigation.map((section, sIdx) => (
              <div key={section.label ?? `section-${sIdx}`} className="space-y-1">
                {section.label && !isCollapsed ? (
                  <div className="px-2.5 pb-1 text-[11px] font-medium tracking-wider text-muted-foreground uppercase">
                    {section.label}
                  </div>
                ) : null}
                {section.items.map((item) => {
                  const itemClass = cn(
                    "group flex w-full items-center gap-2.5 rounded-xl px-2.5 py-2 text-sm font-medium transition-colors",
                    isCollapsed && "justify-center px-0",
                    item.active
                      ? "bg-sidebar-accent text-sidebar-accent-foreground"
                      : "text-muted-foreground hover:bg-sidebar-accent/60 hover:text-sidebar-accent-foreground",
                  );

                  const content = (
                    <>
                      {item.icon ? (
                        <span
                          className={cn(
                            "flex shrink-0 items-center justify-center",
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
                          {item.badge ? (
                            <span className="shrink-0">{item.badge}</span>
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
            ))}
          </nav>

          {isCollapsed ? (
            <div className="flex flex-col items-center gap-1 p-2.5">
              {onToggleTheme ? (
                <button
                  type="button"
                  onClick={onToggleTheme}
                  aria-label="Toggle color theme"
                  className="flex size-8 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-sidebar-accent hover:text-sidebar-accent-foreground"
                >
                  {theme === "dark" ? <SunIcon size={16} /> : <MoonIcon size={16} />}
                </button>
              ) : null}
              <button
                type="button"
                onClick={toggleCollapsed}
                aria-label="Expand sidebar"
                className="flex size-8 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-sidebar-accent hover:text-sidebar-accent-foreground"
              >
                <SidebarSimpleIcon size={16} />
              </button>
            </div>
          ) : sidebarFooter ? (
            <div className="border-t border-sidebar-border p-3">{sidebarFooter}</div>
          ) : null}
        </aside>

        <main className="flex min-w-0 flex-1 flex-col overflow-hidden">
          {headerActions ? (
            <div className="flex shrink-0 items-center justify-end gap-2 px-4 pb-3">
              {headerActions}
            </div>
          ) : null}
          <div className="flex-1 overflow-y-auto px-4 pb-6">{children}</div>
        </main>
      </div>
    </div>
  );
}
