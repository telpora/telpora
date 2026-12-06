import * as React from "react";
import type { OwnerProfile } from "@telpora/shared";
import {
  AlertBanner,
  Form,
  PasswordInput,
  SubmitButton,
  TelporaMark,
  TextInput,
  toast,
} from "@telpora/ui";
import { api, PanelApiError } from "../api";

export interface LoginPageProps {
  baseDomain: string;
  onLogin: (owner: OwnerProfile) => void;
}

export function LoginPage({ baseDomain, onLogin }: LoginPageProps) {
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
    <div className="flex min-h-screen items-center justify-center bg-background p-6">
      <div className="w-full max-w-md space-y-6 rounded-3xl border border-border bg-card p-8">
        <div className="flex flex-col items-center gap-3 text-center">
          <TelporaMark variant="full" className="size-12" />
          <div className="space-y-1">
            <h1 className="text-xl font-semibold tracking-tight">Sign in to Telpora</h1>
            <p className="text-sm text-muted-foreground">
              Personal server at{" "}
              <code className="font-mono text-xs text-foreground">{baseDomain}</code>
            </p>
          </div>
        </div>

        {error ? <AlertBanner variant="destructive" title={error} /> : null}

        <Form onSubmit={handleSubmit} processing={processing}>
          <TextInput
            name="email"
            label="Email"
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
          <SubmitButton className="w-full" loadingLabel="Signing in...">
            Sign in
          </SubmitButton>
        </Form>
      </div>
    </div>
  );
}
