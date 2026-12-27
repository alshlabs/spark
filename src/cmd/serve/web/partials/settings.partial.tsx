import { h, type ComponentChildren } from "preact";
import { Dialog } from "../components/dialog.tsx";
import { Icon } from "../components/icon.tsx";
import { Markdown } from "../components/markdown.tsx";
import { RenameForm } from "../components/rename-form.tsx";
import { TokenForm } from "../components/token-form.tsx";
import {
  rx,
  useInject,
  useRouteParams,
  useRouter,
  useViewModel,
} from "../libs/rx.ts";
import { ToolsService } from "../services/tools.service.ts";
import { UserService } from "../services/user.service.ts";
import { UsagePanel } from "./usage.partial.tsx";

const TABS = [
  { id: "account", name: "Account", icon: "user", Panel: AccountPanel },
  { id: "usage", name: "Usage", icon: "gauge", Panel: UsagePanel },
  { id: "tools", name: "Tools", icon: "plug", Panel: ToolsPanel },
] as const;

export class SettingsViewModel {
  @rx accessor user: UserService;
  @rx accessor tools: ToolsService;
  @rx accessor removeError = "";

  constructor(user: UserService, tools: ToolsService) {
    this.user = user;
    this.tools = tools;
  }

  // Replaces the history entry, so that Back closes the settings.
  openTab(event: MouseEvent, href: string) {
    if (event.ctrlKey || event.metaKey || event.shiftKey) return;
    event.preventDefault();
    navigation.navigate(href, { history: "replace" });
  }

  async removeVariable(name: string) {
    this.removeError = "";
    try {
      await this.tools.remove(name);
    } catch (err) {
      this.removeError = err instanceof Error ? err.message : String(err);
    }
  }
}

export function Settings() {
  const router = useRouter();
  const vm = useViewModel(SettingsViewModel, [
    useInject(UserService),
    useInject(ToolsService),
  ]);
  const { tab } = useRouteParams();
  const current = TABS.find(({ id }) => id === tab) ?? TABS[0];

  return (
    <Dialog title="Settings" onClose={() => router.closeOutlet("overlay")}>
      <div className="settings">
        <nav className="settings-nav" aria-label="Settings">
          {TABS.map(({ id, name, icon }) => {
            const href = router.href({ overlay: `settings/${id}` });
            return (
              <a
                key={id}
                href={href}
                aria-current={id === current.id ? "page" : undefined}
                onClick={(e) => vm.openTab(e, href)}
              >
                <Icon name={icon} />
                {name}
              </a>
            );
          })}
        </nav>
        <div key={current.id} className="settings-content">
          <current.Panel vm={vm} />
        </div>
      </div>
    </Dialog>
  );
}

function AccountPanel({ vm: { user } }: { vm: SettingsViewModel }) {
  return (
    <section>
      <h3>Profile</h3>
      {user.error && (
        <p role="alert">Unable to load your profile: {user.error}</p>
      )}
      <Row name="Profile photo">
        <span className="settings-avatar">{user.initials}</span>
      </Row>
      <Row name="Full name">
        {user.email && (
          <RenameForm
            key={user.fullName}
            title={user.fullName}
            requireChange
            onSave={(name) => user.rename(name)}
          />
        )}
      </Row>
      <Row name="Email">{user.email}</Row>
      <Row name="Session">
        <button
          className="settings-button"
          onClick={() => location.assign("/oauth2/sign_out")}
        >
          Log out
        </button>
      </Row>
    </section>
  );
}

function ToolsPanel({ vm }: { vm: SettingsViewModel }) {
  const { tools } = vm;

  return (
    <section>
      <h3>Your tokens</h3>
      <p>
        {tools.needs.length > 0
          ? "Add your token to use a tool with your own account. Tools with a shared token work without one."
          : "None of the tools need a token from you."}
      </p>
      {tools.needs.length > 0 && (
        <p>
          Tools run without asking. A token that allows changes lets the model
          make them as you.
        </p>
      )}
      {tools.error && (
        <p role="alert">Unable to load the tools: {tools.error}</p>
      )}
      {vm.removeError && <p role="alert">{vm.removeError}</p>}
      {tools.needs.map(
        ({ name, account, description, tools: users, shared }) => (
          <Row
            key={name}
            name={name}
            detail={needDetail(account, users, shared)}
            description={description}
          >
            {account === null ? (
              <TokenForm
                name={name}
                onSave={(value) => tools.save(name, value)}
              />
            ) : (
              <button
                className="settings-button"
                aria-label={`Remove ${name}`}
                onClick={() => vm.removeVariable(name)}
              >
                Remove
              </button>
            )}
          </Row>
        ),
      )}
    </section>
  );
}

/** Who needs a value, and whether the shared one is used for them. */
function needDetail(
  account: string | null,
  users: string[],
  shared: string[],
): string {
  if (account) return `Connected as ${account}`;
  if (account === "") return `Used by ${[...users, ...shared].join(", ")}`;
  const parts = [];
  if (users.length > 0) parts.push(`Needed by ${users.join(", ")}`);
  if (shared.length > 0)
    parts.push(
      `${shared.join(", ")} ${shared.length === 1 ? "uses" : "use"} the shared token`,
    );
  return parts.join(". ");
}

function Row({
  name,
  detail,
  description,
  children,
}: {
  name: string;
  detail?: string;
  /** Markdown. */
  description?: string | null;
  children: ComponentChildren;
}) {
  return (
    <div className="settings-row">
      <div>
        {name}
        {detail && <small>{detail}</small>}
        {description && <Markdown text={description} />}
      </div>
      <div className="settings-value">{children}</div>
    </div>
  );
}
