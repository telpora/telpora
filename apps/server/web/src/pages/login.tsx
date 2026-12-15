import * as React from "react";
import type { OwnerProfile } from "@telpora/shared";
import {
  AlertBanner,
  AuthCardShell,
  Form,
  PasswordInput,
  SubmitButton,
  TextInput,
  toast,
} from "@telpora/ui";
import { api, PanelApiError } from "../api";

export interface LoginPageProps {
  baseDomain: string;
  theme: "light" | "dark";
  onToggleTheme: () => void;
  onLogin: (owner: OwnerProfile) => void;
}

export function LoginPage({
  baseDomain,
  theme,
  onToggleTheme,
  onLogin,
}: LoginPageProps) {
  const [email, setEmail] = React.useState("");
  const [password, setPassword] = React.useState("");
  const [processing, setProcessing] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);

  const handleSubmit = async () => {
    setError(null);
    setProcessing(true);
    try {
      const owner = await api.login({ email: email.trim(), password });
      toast.success("Signed in.");
      onLogin(owner);
    } catch (err) {
      setError(err instanceof PanelApiError ? err.message : "Invalid credentials.");
    } finally {
      setProcessing(false);
    }
  };

  return (
    <AuthCardShell
      title="Sign in to Telpora"
      description={
        <>
          Personal server at{" "}
          <code className="rounded bg-surface-recessed px-1.5 py-0.5 font-mono text-xs text-text-heading">
            {baseDomain}
          </code>
        </>
      }
      theme={theme}
      onToggleTheme={onToggleTheme}
    >
      <div className="space-y-5">
        {error ? <AlertBanner variant="destructive" title={error} /> : null}

        <Form onSubmit={handleSubmit} processing={processing}>
          <TextInput
            name="email"
            label="Owner email"
            type="email"
            autoComplete="email"
            placeholder="owner@example.com"
            value={email}
            onChange={setEmail}
            required
          />
          <PasswordInput
            name="password"
            label="Password"
            autoComplete="current-password"
            value={password}
            onChange={setPassword}
            required
          />
          <SubmitButton className="w-full" loadingLabel="Signing in…">
            Sign in
          </SubmitButton>
        </Form>
      </div>
    </AuthCardShell>
  );
}
