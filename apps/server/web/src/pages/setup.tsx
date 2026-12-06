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

export interface SetupPageProps {
  baseDomain: string;
  onComplete: (owner: OwnerProfile) => void;
}

export function SetupPage({ baseDomain, onComplete }: SetupPageProps) {
  const [email, setEmail] = React.useState("");
  const [password, setPassword] = React.useState("");
  const [confirm, setConfirm] = React.useState("");
  const [processing, setProcessing] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = React.useState<Record<string, string>>({});

  const handleSubmit = async () => {
    const nextErrors: Record<string, string> = {};
    if (!email.trim()) nextErrors.email = "Email is required.";
    if (password.length < 12) nextErrors.password = "Use at least 12 characters.";
    if (password !== confirm) nextErrors.confirm = "Passwords do not match.";
    setFieldErrors(nextErrors);
    if (Object.keys(nextErrors).length > 0) return;

    setError(null);
    setProcessing(true);
    try {
      const owner = await api.setup({ email: email.trim(), password });
      toast.success("Owner account created.");
      onComplete(owner);
    } catch (err) {
      setError(err instanceof PanelApiError ? err.message : "Failed to initialize server.");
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
            <h1 className="text-xl font-semibold tracking-tight">
              Initialize Telpora Server
            </h1>
            <p className="text-sm text-muted-foreground">
              Create the single owner account for{" "}
              <code className="font-mono text-xs text-foreground">{baseDomain}</code>.
            </p>
          </div>
        </div>

        {error ? <AlertBanner variant="destructive" title={error} /> : null}

        <Form onSubmit={handleSubmit} errors={fieldErrors} processing={processing}>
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
            autoComplete="new-password"
            hint="At least 12 characters. Stored with Argon2id."
            value={password}
            onChange={setPassword}
            required
          />
          <PasswordInput
            name="confirm"
            label="Confirm password"
            autoComplete="new-password"
            value={confirm}
            onChange={setConfirm}
            required
          />
          <SubmitButton className="w-full" loadingLabel="Creating owner...">
            Create Owner Account
          </SubmitButton>
        </Form>
      </div>
    </div>
  );
}
