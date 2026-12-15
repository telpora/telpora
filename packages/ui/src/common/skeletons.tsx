import { cn } from "../lib/cn";
import { Skeleton } from "../primitives/skeleton";

export function ResourceListSkeleton({
  rows = 5,
  className,
}: {
  rows?: number;
  className?: string;
}) {
  return (
    <div
      aria-busy="true"
      className={cn(
        "divide-y divide-border-subtle overflow-hidden rounded-2xl bg-card",
        className,
      )}
    >
      {Array.from({ length: rows }).map((_, i) => (
        <div key={i} className="flex items-center gap-3.5 px-4 py-3.5">
          <Skeleton className="size-9 shrink-0 rounded-xl" />
          <div className="min-w-0 flex-1 space-y-2">
            <Skeleton className="h-3.5 w-44 rounded-md" />
            <Skeleton className="h-3 w-28 rounded-md" />
          </div>
          <Skeleton className="hidden h-5 w-20 rounded-full sm:block" />
          <Skeleton className="h-8 w-8 rounded-lg" />
        </div>
      ))}
    </div>
  );
}

export function CardGridSkeleton({
  cards = 4,
  columns = 2,
  className,
}: {
  cards?: number;
  columns?: 2 | 3;
  className?: string;
}) {
  return (
    <div
      aria-busy="true"
      className={cn(
        "grid gap-4",
        columns === 3 ? "sm:grid-cols-2 lg:grid-cols-3" : "sm:grid-cols-2",
        className,
      )}
    >
      {Array.from({ length: cards }).map((_, i) => (
        <div key={i} className="space-y-3 rounded-2xl bg-card p-5">
          <div className="flex items-center gap-3">
            <Skeleton className="size-9 rounded-xl" />
            <div className="flex-1 space-y-2">
              <Skeleton className="h-4 w-32 rounded-md" />
              <Skeleton className="h-3 w-20 rounded-md" />
            </div>
          </div>
          <Skeleton className="h-3 w-full rounded-md" />
          <Skeleton className="h-3 w-3/4 rounded-md" />
        </div>
      ))}
    </div>
  );
}

export function SplitLayoutSkeleton({
  rows = 4,
  className,
}: {
  rows?: number;
  className?: string;
}) {
  return (
    <div
      aria-busy="true"
      className={cn(
        "grid grid-cols-1 gap-5 lg:grid-cols-[minmax(0,1fr)_320px] lg:items-start",
        className,
      )}
    >
      <div className="space-y-4">
        <ResourceListSkeleton rows={rows} />
      </div>
      <div className="space-y-4">
        <div className="space-y-3 rounded-2xl bg-card p-5">
          <Skeleton className="h-4 w-28 rounded-md" />
          <Skeleton className="h-8 w-full rounded-xl" />
          <Skeleton className="h-8 w-full rounded-xl" />
          <Skeleton className="h-8 w-full rounded-xl" />
        </div>
      </div>
    </div>
  );
}

export function SettingsSkeleton({ className }: { className?: string }) {
  return (
    <div
      aria-busy="true"
      className={cn("space-y-4 rounded-2xl bg-card p-5", className)}
    >
      <div className="space-y-2 border-b border-border-subtle pb-4">
        <Skeleton className="h-4 w-40 rounded-md" />
        <Skeleton className="h-3 w-64 rounded-md" />
      </div>
      {Array.from({ length: 3 }).map((_, i) => (
        <div key={i} className="flex items-center justify-between gap-4 py-2">
          <div className="space-y-1.5">
            <Skeleton className="h-3.5 w-32 rounded-md" />
            <Skeleton className="h-3 w-52 rounded-md" />
          </div>
          <Skeleton className="h-9 w-44 rounded-xl" />
        </div>
      ))}
    </div>
  );
}
