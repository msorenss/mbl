import { createSignal, For, onMount, Show } from "solid-js";
import client from "../../api/client";
import type { components } from "../../api/schema";
import FriendsAdmin from "../../components/FriendsAdmin";
import Invites from "../../components/Invites";
import UserAccountActions from "../../components/UserAccountActions";
import UserPermissions from "../../components/UserPermissions";
import { Button } from "../../components/ui/Button";
import { Dialog } from "../../components/ui/Dialog";
import { EmptyState } from "../../components/ui/EmptyState";
import { PageHeader } from "../../components/ui/PageHeader";
import { StatusPill } from "../../components/ui/StatusPill";
import { useAuth } from "../../context/AuthContext";
import { useToast } from "../../context/ToastContext";
import { useI18n } from "../../i18n";

type UserDto = components["schemas"]["UserDto"];

export function Users() {
  const { user: currentUser } = useAuth();
  const { showToast } = useToast();
  const { t } = useI18n();

  const [users, setUsers] = createSignal<UserDto[]>([]);
  const [loading, setLoading] = createSignal(true);
  const [showCreateModal, setShowCreateModal] = createSignal(false);

  // Form state
  const [newUsername, setNewUsername] = createSignal("");
  const [newDisplayName, setNewDisplayName] = createSignal("");
  const [newPassword, setNewPassword] = createSignal("");
  const [newIsAdmin, setNewIsAdmin] = createSignal(false);
  const [isSubmitting, setIsSubmitting] = createSignal(false);

  const loadUsers = async () => {
    setLoading(true);
    try {
      const { data, error } = await client.GET("/api/v1/users");
      if (error) throw new Error("Could not load users");
      if (data) setUsers(data);
    } catch {
      showToast({
        title: "Error",
        message: "Could not load users. Reload to retry.",
        type: "error",
      });
    } finally {
      setLoading(false);
    }
  };

  const handleCreateUser = async (e: Event) => {
    e.preventDefault();
    if (!newUsername().trim() || !newPassword()) {
      showToast({
        title: "Check the form",
        message: "Username and password are required",
        type: "danger",
      });
      return;
    }
    if (newPassword().length < 8) {
      showToast({
        title: "Check the form",
        message: "Password must be at least 8 characters",
        type: "danger",
      });
      return;
    }

    setIsSubmitting(true);
    try {
      const { data, error } = await client.POST("/api/v1/users", {
        body: {
          username: newUsername().trim(),
          password: newPassword(),
          displayName: newDisplayName().trim() || undefined,
          isAdmin: newIsAdmin(),
        },
      });

      if (data && !error) {
        showToast({
          title: "User created",
          message: `User ${data.username} created`,
          type: "success",
        });
        setShowCreateModal(false);
        setNewUsername("");
        setNewDisplayName("");
        setNewPassword("");
        setNewIsAdmin(false);
        await loadUsers();
      } else {
        showToast({
          title: "Creation failed",
          message: error ? String(error) : "Failed to create user",
          type: "danger",
        });
      }
    } catch (e) {
      showToast({
        title: "Error",
        message: e instanceof Error ? e.message : "Error creating user",
        type: "danger",
      });
    } finally {
      setIsSubmitting(false);
    }
  };

  const handleDeleteUser = async (userToDelete: UserDto) => {
    if (userToDelete.id === currentUser()?.id) {
      showToast({
        title: "Action denied",
        message: "You cannot delete your own account",
        type: "warning",
      });
      return;
    }

    if (!confirm(`Are you sure you want to delete user '${userToDelete.username}'?`)) {
      return;
    }

    try {
      const { error } = await client.DELETE("/api/v1/users/{id}", {
        params: { path: { id: userToDelete.id } },
      });

      if (!error) {
        showToast({
          title: "User deleted",
          message: `User ${userToDelete.username} deleted`,
          type: "info",
        });
        await loadUsers();
      } else {
        showToast({ title: "Delete failed", message: String(error), type: "danger" });
      }
    } catch (e) {
      showToast({
        title: "Error",
        message: e instanceof Error ? e.message : "Network error",
        type: "danger",
      });
    }
  };

  onMount(loadUsers);

  return (
    <div class="mbl-page">
      <PageHeader
        title="Users"
        intro="Accounts, roles, profiles and invitations."
        actions={
          <Button variant="primary" onClick={() => setShowCreateModal(true)}>
            {t("Create user")}
          </Button>
        }
      />

      <Show when={!loading()} fallback={<EmptyState loading title="Loading users…" />}>
        <div class="mbl-table-wrap">
          <table class="mbl-table">
            <thead>
              <tr>
                <th>{t("Username")}</th>
                <th>{t("Display name")}</th>
                <th>{t("Role")}</th>
                <th>{t("Created")}</th>
                <th class="mbl-table-actions">{t("Actions")}</th>
              </tr>
            </thead>
            <tbody>
              <For each={users()}>
                {(u) => (
                  <tr>
                    <td class="mbl-table-title">{u.username}</td>
                    <td data-label={t("Display name")}>{u.displayName || "–"}</td>
                    <td data-label={t("Role")}>
                      <StatusPill tone={u.isAdmin ? "accent" : "neutral"}>
                        {u.isAdmin ? t("Admin") : t("User")}
                      </StatusPill>
                    </td>
                    <td data-label={t("Created")}>{new Date(u.createdAt).toLocaleDateString()}</td>
                    <td class="mbl-table-actions">
                      <UserPermissions user={u} />
                      <Show when={u.id !== currentUser()?.id}>
                        <UserAccountActions user={u} onChanged={() => void loadUsers()} />
                        <Button
                          variant="ghost"
                          onClick={() => handleDeleteUser(u)}
                          title={t("Delete user account")}
                        >
                          {t("Delete")}
                        </Button>
                      </Show>
                    </td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </Show>

      {/* Create User Modal */}
      <Dialog open={showCreateModal()} onOpenChange={setShowCreateModal} title={t("Create user")}>
        <form
          onSubmit={handleCreateUser}
          style={{ display: "flex", "flex-direction": "column", gap: "14px" }}
        >
          <div>
            <label
              for="create-username"
              style={{
                display: "block",
                "margin-bottom": "6px",
                "font-size": "13px",
                "font-weight": "600",
              }}
            >
              Username
            </label>
            <input
              id="create-username"
              type="text"
              value={newUsername()}
              onInput={(e) => setNewUsername(e.currentTarget.value)}
              placeholder="e.g. alice"
              style={{
                width: "100%",
                padding: "9px 12px",
                background: "var(--bg-base)",
                border: "1px solid var(--border)",
                "border-radius": "var(--radius-sm)",
                color: "var(--text-primary)",
                "font-size": "14px",
              }}
            />
          </div>

          <div>
            <label
              for="create-displayname"
              style={{
                display: "block",
                "margin-bottom": "6px",
                "font-size": "13px",
                "font-weight": "600",
              }}
            >
              Display name (optional)
            </label>
            <input
              id="create-displayname"
              type="text"
              value={newDisplayName()}
              onInput={(e) => setNewDisplayName(e.currentTarget.value)}
              placeholder="e.g. Alice Smith"
              style={{
                width: "100%",
                padding: "9px 12px",
                background: "var(--bg-base)",
                border: "1px solid var(--border)",
                "border-radius": "var(--radius-sm)",
                color: "var(--text-primary)",
                "font-size": "14px",
              }}
            />
          </div>

          <div>
            <label
              for="create-password"
              style={{
                display: "block",
                "margin-bottom": "6px",
                "font-size": "13px",
                "font-weight": "600",
              }}
            >
              Password (min. 8 characters)
            </label>
            <input
              id="create-password"
              type="password"
              value={newPassword()}
              onInput={(e) => setNewPassword(e.currentTarget.value)}
              placeholder="••••••••"
              style={{
                width: "100%",
                padding: "9px 12px",
                background: "var(--bg-base)",
                border: "1px solid var(--border)",
                "border-radius": "var(--radius-sm)",
                color: "var(--text-primary)",
                "font-size": "14px",
              }}
            />
          </div>

          <label
            style={{
              display: "flex",
              "align-items": "center",
              gap: "8px",
              "font-size": "13px",
              "margin-top": "4px",
              cursor: "pointer",
            }}
          >
            <input
              type="checkbox"
              checked={newIsAdmin()}
              onChange={(e) => setNewIsAdmin(e.currentTarget.checked)}
              style={{ "accent-color": "var(--accent)" }}
            />
            <span>Grant Administrator privileges</span>
          </label>

          <div
            style={{
              display: "flex",
              "justify-content": "flex-end",
              gap: "10px",
              "margin-top": "12px",
            }}
          >
            <button
              type="button"
              onClick={() => setShowCreateModal(false)}
              style={{
                padding: "8px 14px",
                background: "var(--bg-card)",
                border: "1px solid var(--border)",
                color: "var(--text-primary)",
                "border-radius": "var(--radius-sm)",
                cursor: "pointer",
              }}
            >
              Cancel
            </button>
            <button
              type="submit"
              disabled={isSubmitting()}
              style={{
                padding: "8px 16px",
                background: "var(--accent)",
                color: "var(--accent-on)",
                border: "none",
                "border-radius": "var(--radius-sm)",
                "font-weight": "600",
                cursor: isSubmitting() ? "not-allowed" : "pointer",
              }}
            >
              {isSubmitting() ? "Creating..." : "Create user"}
            </button>
          </div>
        </form>
      </Dialog>
      <Invites />
      <FriendsAdmin />
    </div>
  );
}
export default Users;
