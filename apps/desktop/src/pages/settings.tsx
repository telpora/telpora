import * as React from "react";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  Form,
  KeyValueList,
  PageHeader,
  PortInput,
  SubmitButton,
  SwitchInput,
  toast,
} from "@telpora/ui";
import type { ProfileSnapshot } from "../lib/ipc";

interface SettingsPageProps {
  snapshot: ProfileSnapshot;
  inspectorPort: number;
  onInspectorPortChange: (port: number) => void;
  theme: "light" | "dark";
  onToggleTheme: () => void;
}

export function SettingsPage({
  snapshot,
  inspectorPort,
  onInspectorPortChange,
  theme,
  onToggleTheme,
}: SettingsPageProps) {
  const [portDraft, setPortDraft] = React.useState<number | "">(inspectorPort);
  const [launchAtLogin, setLaunchAtLogin] = React.useState(false);

  const handleSave = () => {
    if (portDraft === "" || portDraft < 1024 || portDraft > 65535) {
      toast.error("Inspector port must be between 1024 and 65535.");
      return;
    }
    onInspectorPortChange(portDraft);
    toast.success(`Inspector port updated to 127.0.0.1:${portDraft}`);
  };

  return (
    <div className="space-y-6">
      <PageHeader
        eyebrow="Workbench Preferences"
        title="Settings"
        description="Configure local inspector binding, appearance, and desktop runtime preferences."
      />

      <Card>
        <CardHeader>
          <CardTitle className="text-sm">Local Workbench</CardTitle>
          <CardDescription>
            Preferences are stored locally and apply across all profiles.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <Form onSubmit={handleSave}>
            <PortInput
              name="inspector_port"
              label="Local Inspector Port"
              hint="Default is 4040 on 127.0.0.1 (matches telpora CLI)."
              value={portDraft}
              onChange={setPortDraft}
            />
            <SwitchInput
              name="dark_mode"
              label="Dark Appearance"
              hint="Use Telpora's calm dark layered surface (#101010 / #181818 / #c4e58a)."
              checked={theme === "dark"}
              onChange={() => onToggleTheme()}
            />
            <SwitchInput
              name="launch_at_login"
              label="Launch at Login"
              hint="Start Telpora Desktop minimized to the system tray on sign-in."
              checked={launchAtLogin}
              onChange={setLaunchAtLogin}
            />
            <div>
              <SubmitButton>Save Preferences</SubmitButton>
            </div>
          </Form>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle className="text-sm">Active Runtime</CardTitle>
          <CardDescription>Current profile and credential binding details.</CardDescription>
        </CardHeader>
        <CardContent>
          <KeyValueList
            items={[
              { label: "Active Profile", value: snapshot.profile.name, mono: true },
              { label: "Edition", value: snapshot.capabilities.edition },
              { label: "Bound Server", value: snapshot.profile.server_url, mono: true },
              { label: "Credential Storage", value: snapshot.profile.token_ref, mono: true },
            ]}
          />
        </CardContent>
      </Card>
    </div>
  );
}
