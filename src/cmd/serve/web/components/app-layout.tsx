import { h } from "preact";
import type { ComponentChildren } from "preact";
import { useEffect } from "preact/hooks";
import { getMe, logout } from "../api.ts";
import {
  LogoutIcon,
  SettingsIcon,
  SkillsIcon,
  TasksIcon,
  UserIcon,
  UsersIcon,
  WorkflowIcon,
} from "./icons.tsx";

function NavItem({
  path,
  item,
}: {
  path: string;
  item: { href: string; label: string; icon: ComponentChildren };
}) {
  return (
    <a
      class={
        path === item.href || path.startsWith(`${item.href}/`)
          ? "app-nav-item active"
          : "app-nav-item"
      }
      href={item.href}
    >
      {item.icon}
      <span>{item.label}</span>
    </a>
  );
}

/**
 * Application shell: the navigation rail beside the page content. Sets the signed-in user's role on
 * `<body data-role>`, which hides `.write-only` and `.admin-only` elements the role cannot use.
 */
export function AppLayout({ children }: { children: ComponentChildren }) {
  const path = location.pathname;
  useEffect(() => {
    getMe()
      .then((me) => (document.body.dataset.role = me.role))
      .catch((e: Error) => console.error(e));
  }, []);
  return (
    <div class="app-layout">
      <nav class="app-nav">
        {/* <a class="app-logo" href="/">
          S
        </a> */}
        <NavItem
          path={path}
          item={{ href: "/", label: "Tasks", icon: <TasksIcon /> }}
        />
        <NavItem
          path={path}
          item={{ href: "/workflows", label: "Flows", icon: <WorkflowIcon /> }}
        />
        <NavItem
          path={path}
          item={{ href: "/skills", label: "Skills", icon: <SkillsIcon /> }}
        />
        <a
          class={
            path === "/account"
              ? "app-nav-item app-nav-bottom active"
              : "app-nav-item app-nav-bottom"
          }
          href="/account"
        >
          <UserIcon />
          <span>Account</span>
        </a>
        <a
          class={
            path.startsWith("/users")
              ? "app-nav-item admin-only active"
              : "app-nav-item admin-only"
          }
          href="/users"
        >
          <UsersIcon />
          <span>Users</span>
        </a>
        <a
          class={
            path === "/settings"
              ? "app-nav-item admin-only active"
              : "app-nav-item admin-only"
          }
          href="/settings"
        >
          <SettingsIcon />
          <span>Settings</span>
        </a>
        <button
          class="app-nav-item"
          type="button"
          onClick={() =>
            logout()
              .then(() => navigation.navigate("/login"))
              .catch((e: Error) => console.error(e))
          }
        >
          <LogoutIcon />
          <span>Logout</span>
        </button>
      </nav>
      <div class="app-panel">{children}</div>
    </div>
  );
}

/** Title bar at the top of a page, with optional actions on the right. */
export function PageHeader({
  icon,
  title,
  children,
}: {
  icon: ComponentChildren;
  title: string;
  children?: ComponentChildren;
}) {
  return (
    <header class="page-header">
      <h1>
        {icon}
        {title}
      </h1>
      {children}
    </header>
  );
}
