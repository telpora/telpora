import * as React from "react";
import type { OwnerProfile } from "@telpora/shared";
import { CheckCircleIcon, CircleIcon } from "@phosphor-icons/react";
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

export interface SetupPageProps {
  baseDomain: string;
  theme: "light" | "dark";
  onToggleTheme: () => void;
  onComplete: (owner: OwnerProfile) => void;
}

export function SetupPage({
  baseDomain,
  theme,
  onToggleTheme,
  onComplete,
}: SetupPageProps) {
  const [email, setEmail] = React.useState("");
  const [password, setPassword] = React.useState("");
  const [confirm, setConfirm] = React.useState("");
  const [processing, setProcessing] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = React.useState<Record<string, string>>({});

  const hasMinLength = password.length >= 12;
  const passwordsMatch = password.length > 0 && password === confirm;

  const handleSubmit = async () => {
    const nextErrors: Record<string, string> = {};
    if (!email.trim()) nextErrors.email = "Email is required.";
    if (!hasMinLength) nextErrors.password = "Use at least 12 characters.";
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
    <AuthCardShell
      title="Initialize Telpora Server"
      description={
        <>
          Create the single owner account for{" "}
          <code className="rounded bg-surface-recessed px-1.5 py-0.5 font-mono text-xs text-text-heading">
            {baseDomain}
          </code>
          .
        </>
      }
      theme={theme}
      onToggleTheme={onToggleTheme}
    >
      <div className="space-y-5">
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

          <div className="space-y-1.5 rounded-xl bg-card-nested px-3.5 py-3 text-xs">
            <div className="flex items-center gap-2">
              {hasMinLength ? (
                <CheckCircleIcon size={14} weight="fill" className="text-success" />
              ) : (
                <CircleIcon size={14} className="text-text-hint" />
              )}
              <span className={hasMinLength ? "text-text-heading" : "text-text-secondary"}>
                At least 12 characters ({password.length}/12)
              </span>
            </div>
            <div className="flex items-center gap-2">
              {passwordsMatch ? (
                <CheckCircleIcon size={14} weight="fill" className="text-success" />
              ) : (
                <CircleIcon size={14} className="text-text-hint" />
              )}
              <span className={passwordsMatch ? "text-text-heading" : "text-text-secondary"}>
                Passwords match
              </span>
            </div>
          </div>

          <SubmitButton className="w-full" loadingLabel="Creating owner…">
            Create Owner Account
          </SubmitButton>
        </Form>
      </div>
    </AuthCardShell>
  );
}
