import * as React from "react";
import { ArrowClockwiseIcon, ArrowSquareOutIcon, TerminalWindowIcon } from "@phosphor-icons/react";
import {
  AlertBanner,
  Button,
  Card,
  CardContent,
  EmptyState,
  PageHeader,
  StatusBadge,
} from "@telpora/ui";

interface InspectorPageProps {
  inspectorPort: number;
}

export function InspectorPage({ inspectorPort }: InspectorPageProps) {
  const [reloadKey, setReloadKey] = React.useState(0);
  const [embedAvailable, setEmbedAvailable] = React.useState(true);
  const inspectorUrl = `http://127.0.0.1:${inspectorPort}/`;

  return (
    <div className="flex h-full flex-col gap-4">
      <PageHeader
        eyebrow="100% Free · Server & Cloud"
        title="Local Traffic Inspector"
        description="Live ring-buffer HTTP capture, TOML webhook decoders, and 1-click localhost replay."
        actions={
          <div className="flex items-center gap-2">
            <StatusBadge
              status={embedAvailable ? "active" : "inactive"}
              label={`127.0.0.1:${inspectorPort}`}
              pulse={embedAvailable}
            />
            <Button
              variant="outline"
              size="sm"
              onClick={() => {
                setEmbedAvailable(true);
                setReloadKey((k) => k + 1);
              }}
            >
              <ArrowClockwiseIcon size={16} />
              Reload
            </Button>
            <Button
              variant="outline"
              size="sm"
              onClick={() => window.open(inspectorUrl, "_blank", "noopener,noreferrer")}
            >
              <ArrowSquareOutIcon size={16} />
              Open in Browser
            </Button>
          </div>
        }
      />

      <AlertBanner
        variant="info"
        title="Embedded Local Inspector"
        description={`Renders the local Telpora Inspector SPA served on ${inspectorUrl}. Start any tunnel to stream requests in real time.`}
      />

      <Card className="flex min-h-[480px] flex-1 overflow-hidden">
        <CardContent className="flex flex-1 flex-col p-0">
          {embedAvailable ? (
            <iframe
              key={reloadKey}
              title="Telpora Local Web Inspector"
              src={inspectorUrl}
              onError={() => setEmbedAvailable(false)}
              className="h-full min-h-[480px] w-full flex-1 border-0 bg-background"
            />
          ) : (
            <div className="flex flex-1 items-center justify-center p-6">
              <EmptyState
                icon={<TerminalWindowIcon size={22} weight="duotone" />}
                title="Local Inspector not listening"
                description={`Start a tunnel or run telpora to start the local inspector server on 127.0.0.1:${inspectorPort}.`}
                action={
                  <Button onClick={() => setEmbedAvailable(true)}>
                    <ArrowClockwiseIcon size={16} />
                    Retry Connection
                  </Button>
                }
              />
            </div>
          )}
        </CardContent>
      </Card>
    </div>
  );
}
