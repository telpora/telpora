import { useEffect, useMemo, useState } from "react";
import {
  ArrowRightIcon,
  ArrowSquareOutIcon,
  CaretLeftIcon,
  CaretRightIcon,
  CopyIcon,
  DotsThreeIcon,
  FolderOpenIcon,
  LightningIcon,
  SlidersHorizontalIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type { ManagedTunnel, SavedTarget } from "@telpora/shared";
import {
  Badge,
  Button,
  ConfirmDialog,
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  EmptyState,
  FeatureIllustration,
  Input,
  InputGroup,
  InputGroupActions,
  ResourceList,
  ResourceRow,
  SearchInput,
  SectionCard,
  Switch,
  toast,
  writeClipboardText,
} from "@telpora/ui";
import { ipc, openExternalUrl, pickFolderDialog } from "../../lib/ipc";
import { isWindows } from "../../lib/platform";
import { formatCompactPath } from "../../lib/services";
import type { OpenTunnelDrawerOptions } from "../../pages/tunnels";

const PAGE_SIZE = 8;

function formatLastShared(ts: number): string {
  const diff = Math.max(0, Date.now() - ts);
  const mins = Math.floor(diff / 60_000);
  if (mins < 1) return "Just now";
  if (mins < 60) return `${mins}m ago`;
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return `${hrs}h ago`;
  const days = Math.floor(hrs / 24);
  return `${days}d ago`;
}

export interface StaticFoldersTabProps {
  folders: SavedTarget[];
  tunnels: ManagedTunnel[];
  onTunnelStarted: (tunnel: ManagedTunnel) => void;
  onSelectLiveTunnel: (tunnelId: string) => void;
  onConfigureFolder: (
    mode: "http" | "static" | "tcp",
    target?: string,
    options?: OpenTunnelDrawerOptions,
  ) => void;
}

export function StaticFoldersTab({
  folders,
  tunnels,
  onTunnelStarted,
  onSelectLiveTunnel,
  onConfigureFolder,
}: StaticFoldersTabProps) {
  const [folderInput, setFolderInput] = useState("");
  const [folderSpa, setFolderSpa] = useState(true);
  const [folderQuery, setFolderQuery] = useState("");
  const [folderPage, setFolderPage] = useState(1);
  const [sharingKey, setSharingKey] = useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<SavedTarget | null>(null);

  useEffect(() => {
    setFolderPage(1);
  }, [folderQuery]);

  const sortedFolders = useMemo(() => {
    const q = folderQuery.trim().toLowerCase();
    const matched = q
      ? folders.filter(
          (f) =>
            (f.name ?? "").toLowerCase().includes(q) ||
            f.target.toLowerCase().includes(q),
        )
      : folders;

    return [...matched].sort((a, b) => {
      const aLive = tunnels.some(
        (t) =>
          t.kind === "static_folder" &&
          (t.saved_target_id === a.id || t.local_target === a.target),
      );
      const bLive = tunnels.some(
        (t) =>
          t.kind === "static_folder" &&
          (t.saved_target_id === b.id || t.local_target === b.target),
      );
      if (aLive !== bLive) return aLive ? -1 : 1;
      return (b.last_used_at_ms ?? 0) - (a.last_used_at_ms ?? 0);
    });
  }, [folders, tunnels, folderQuery]);

  const totalPages = Math.max(1, Math.ceil(sortedFolders.length / PAGE_SIZE));
  const safePage = Math.min(folderPage, totalPages);
  const pagedFolders = useMemo(
    () => sortedFolders.slice((safePage - 1) * PAGE_SIZE, safePage * PAGE_SIZE),
    [sortedFolders, safePage],
  );

  const handleShareFolder = async (path: string) => {
    const clean = path.trim();
    if (!clean) {
      toast.error("Choose a folder path to share.");
      return;
    }
    setSharingKey(clean);
    try {
      const tunnel = await ipc.startStaticFolderTunnel({
        folder_path: clean,
        name: null,
        spa: folderSpa,
        dir_listing: false,
        save_target: true,
      });
      setFolderInput("");
      toast.success(`Shared ${tunnel.public_urls[0] ?? tunnel.name}`);
      onTunnelStarted(tunnel);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setSharingKey(null);
    }
  };

  const handleStartSavedFolder = async (folder: SavedTarget) => {
    setSharingKey(folder.id);
    try {
      const tunnel = await ipc.startSavedTarget(folder.id);
      toast.success(`Shared ${tunnel.public_urls[0] ?? folder.name}`);
      onTunnelStarted(tunnel);
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setSharingKey(null);
    }
  };

  const handleBrowse = async () => {
    const picked = await pickFolderDialog("Choose static folder to share");
    if (picked) {
      setFolderInput(picked);
    }
  };

  return (
    <div className="min-h-0 flex-1 overflow-y-auto px-6 py-5">
      <div className="mx-auto max-w-[1040px]">
        <SectionCard
          flush
          icon={<FolderOpenIcon weight="duotone" />}
          title="Static Folders"
          description="Serve local build folders over HTTPS."
          actions={
            folders.length > 0 ? (
              <SearchInput
                value={folderQuery}
                onChange={setFolderQuery}
                placeholder="Filter folders…"
                wrapperClassName="w-full sm:w-56"
              />
            ) : undefined
          }
          footer={
            totalPages > 1 ? (
              <>
                <span className="tabular-nums">
                  Showing{" "}
                  <strong className="text-text-heading">
                    {(safePage - 1) * PAGE_SIZE + 1}–
                    {Math.min(safePage * PAGE_SIZE, sortedFolders.length)}
                  </strong>{" "}
                  of{" "}
                  <strong className="text-text-heading">
                    {sortedFolders.length}
                  </strong>
                </span>
                <div className="flex items-center gap-2">
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={safePage <= 1}
                    onClick={() => setFolderPage((p) => Math.max(1, p - 1))}
                  >
                    <CaretLeftIcon size={14} />
                    Previous
                  </Button>
                  <span className="px-1 font-mono text-[11px] text-text-muted tabular-nums">
                    {safePage} / {totalPages}
                  </span>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={safePage >= totalPages}
                    onClick={() =>
                      setFolderPage((p) => Math.min(totalPages, p + 1))
                    }
                  >
                    Next
                    <CaretRightIcon size={14} />
                  </Button>
                </div>
              </>
            ) : undefined
          }
        >
          {/* Compact quick-add strip inside the same card */}
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void handleShareFolder(folderInput);
            }}
            className="flex flex-col gap-3 border-b border-border-subtle bg-surface-recessed/40 px-5 py-3.5 sm:flex-row sm:items-center"
          >
            <InputGroup className="min-w-0 flex-1 bg-card">
              <Input
                type="text"
                value={folderInput}
                onChange={(e) => setFolderInput(e.target.value)}
                placeholder={
                  isWindows
                    ? "C:\\Projects\\my-app\\dist"
                    : "~/projects/my-app/dist"
                }
                className="font-mono text-[13px]"
              />
              <InputGroupActions>
                <Button
                  type="button"
                  size="xs"
                  variant="secondary"
                  onClick={() => void handleBrowse()}
                >
                  <FolderOpenIcon size={14} />
                  Browse…
                </Button>
                <Button
                  type="submit"
                  size="xs"
                  disabled={sharingKey !== null || !folderInput.trim()}
                >
                  <LightningIcon size={12} weight="fill" />
                  {sharingKey === folderInput.trim() && folderInput.trim()
                    ? "Sharing…"
                    : "Share"}
                </Button>
              </InputGroupActions>
            </InputGroup>

            <label className="flex shrink-0 cursor-pointer items-center gap-2 text-xs text-text-secondary select-none">
              <span>SPA</span>
              <Switch
                size="sm"
                checked={folderSpa}
                onCheckedChange={setFolderSpa}
              />
            </label>
          </form>

          {pagedFolders.length === 0 ? (
            <div className="p-8">
              <EmptyState
                compact
                filtered={Boolean(folderQuery.trim())}
                illustration={<FeatureIllustration name="tunnels" size="md" />}
                title={
                  folderQuery.trim()
                    ? "No matching folders"
                    : "No static folders yet"
                }
                description={
                  folderQuery.trim()
                    ? "Try a different folder name or path."
                    : "Pick or paste a local folder above to serve it over HTTPS."
                }
                action={
                  folderQuery.trim() ? (
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => setFolderQuery("")}
                    >
                      Clear search
                    </Button>
                  ) : (
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => void handleBrowse()}
                    >
                      <FolderOpenIcon size={14} />
                      Browse Folder…
                    </Button>
                  )
                }
              />
            </div>
          ) : (
            <ResourceList contained={false}>
              {pagedFolders.map((folder) => {
                const liveTunnel = tunnels.find(
                  (t) =>
                    t.kind === "static_folder" &&
                    (t.saved_target_id === folder.id ||
                      t.local_target === folder.target),
                );
                const liveUrl = liveTunnel?.public_urls[0] ?? "";
                const folderLabel =
                  folder.name ||
                  folder.target.split(/[\\/]/).filter(Boolean).pop() ||
                  folder.target;
                const customAddr = folder.domain || folder.subdomain;
                const compactPath = formatCompactPath(folder.target);

                return (
                  <ResourceRow
                    key={folder.id}
                    leading={
                      <FolderOpenIcon
                        size={17}
                        weight="duotone"
                        className={
                          liveTunnel
                            ? "text-foreground dark:text-brand-accent"
                            : "text-text-secondary"
                        }
                      />
                    }
                    title={
                      <>
                        <span className="truncate">{folderLabel}</span>
                        {folder.spa ? (
                          <Badge variant="secondary" className="text-[10px]">
                            SPA
                          </Badge>
                        ) : null}
                        {folder.dir_listing ? (
                          <Badge variant="outline" className="text-[10px]">
                            Dir
                          </Badge>
                        ) : null}
                        {customAddr ? (
                          <Badge
                            variant="accent"
                            className="font-mono text-[10px]"
                          >
                            {customAddr}
                          </Badge>
                        ) : null}
                      </>
                    }
                    subtitle={
                      <>
                        <span
                          className="truncate font-mono"
                          title={folder.target}
                        >
                          {compactPath}
                        </span>
                        {liveUrl ? (
                          <>
                            <span>·</span>
                            <button
                              type="button"
                              onClick={() => void openExternalUrl(liveUrl)}
                              className="truncate font-mono text-text-heading underline-offset-4 hover:underline"
                            >
                              {liveUrl.replace(/^https?:\/\//, "")}
                            </button>
                          </>
                        ) : folder.last_used_at_ms ? (
                          <>
                            <span>·</span>
                            <span>
                              {formatLastShared(folder.last_used_at_ms)}
                            </span>
                          </>
                        ) : null}
                      </>
                    }
                    actions={
                      <div className="flex items-center gap-1.5">
                        {liveTunnel ? (
                          <Button
                            size="xs"
                            variant="ghost"
                            className="text-success hover:bg-success-soft hover:text-success"
                            onClick={() => onSelectLiveTunnel(liveTunnel.id)}
                          >
                            Live
                            <ArrowRightIcon size={12} />
                          </Button>
                        ) : (
                          <Button
                            size="xs"
                            variant="outline"
                            disabled={sharingKey === folder.id}
                            onClick={() => void handleStartSavedFolder(folder)}
                          >
                            <LightningIcon size={12} weight="fill" />
                            {sharingKey === folder.id ? "Sharing…" : "Share"}
                          </Button>
                        )}

                        <DropdownMenu>
                          <DropdownMenuTrigger
                            render={
                              <Button
                                size="icon-xs"
                                variant="ghost"
                                aria-label="Folder actions"
                              />
                            }
                          >
                            <DotsThreeIcon size={16} weight="bold" />
                          </DropdownMenuTrigger>
                          <DropdownMenuContent align="end" className="w-44">
                            <DropdownMenuItem
                              onClick={() =>
                                onConfigureFolder("static", folder.target, {
                                  savedTarget: folder,
                                  defaultRemember: true,
                                  isRunning: Boolean(liveTunnel),
                                })
                              }
                            >
                              <SlidersHorizontalIcon size={14} />
                              <span>Configure</span>
                            </DropdownMenuItem>
                            <DropdownMenuItem
                              onClick={() => {
                                void writeClipboardText(folder.target);
                                toast.success("Copied folder path");
                              }}
                            >
                              <CopyIcon size={14} />
                              <span>Copy path</span>
                            </DropdownMenuItem>
                            {liveUrl ? (
                              <>
                                <DropdownMenuItem
                                  onClick={() => {
                                    void writeClipboardText(liveUrl);
                                    toast.success("Copied public URL");
                                  }}
                                >
                                  <CopyIcon size={14} />
                                  <span>Copy public URL</span>
                                </DropdownMenuItem>
                                <DropdownMenuItem
                                  onClick={() => void openExternalUrl(liveUrl)}
                                >
                                  <ArrowSquareOutIcon size={14} />
                                  <span>Open in browser</span>
                                </DropdownMenuItem>
                              </>
                            ) : null}
                            <DropdownMenuSeparator />
                            <DropdownMenuItem
                              variant="destructive"
                              onClick={() => setDeleteTarget(folder)}
                            >
                              <TrashIcon size={14} />
                              <span>Remove</span>
                            </DropdownMenuItem>
                          </DropdownMenuContent>
                        </DropdownMenu>
                      </div>
                    }
                  />
                );
              })}
            </ResourceList>
          )}
        </SectionCard>
      </div>

      <ConfirmDialog
        open={deleteTarget !== null}
        onOpenChange={(open) => {
          if (!open) setDeleteTarget(null);
        }}
        variant="destructive"
        title="Remove static folder?"
        description={
          deleteTarget
            ? `Settings for ${deleteTarget.name || formatCompactPath(deleteTarget.target)} will be removed. Local files are not affected.`
            : ""
        }
        confirmLabel="Remove"
        onConfirm={async () => {
          const target = deleteTarget;
          setDeleteTarget(null);
          if (!target) return;
          try {
            await ipc.deleteSavedTarget(target.id);
            toast.success(`Removed ${target.name || formatCompactPath(target.target)}`);
          } catch (err) {
            toast.error(err instanceof Error ? err.message : String(err));
          }
        }}
      />
    </div>
  );
}
