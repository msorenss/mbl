import ChangePasswordForm from "../components/ChangePasswordForm";
import { Button } from "../components/ui";
import { useAuth } from "../context/AuthContext";

/** Shown instead of the app after an administrator set a temporary password. */
export default function MustChangePassword() {
  const { refreshUser, logout } = useAuth();
  return (
    <main style={{ "max-width": "420px", margin: "10vh auto", padding: "0 16px" }}>
      <h1 style={{ "font-size": "24px" }}>Choose a new password</h1>
      <p style={{ color: "var(--text-secondary)" }}>
        An administrator gave you a temporary password. Choose your own to continue.
      </p>
      <ChangePasswordForm current="Temporary password" onDone={() => void refreshUser()} />
      <div style={{ "margin-top": "16px" }}>
        <Button variant="secondary" onClick={() => void logout()}>
          Sign out
        </Button>
      </div>
    </main>
  );
}
