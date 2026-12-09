import { h } from "preact";
import type { ComponentChildren } from "preact";
import {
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

/** Application shell: the navigation rail beside the page content. */
export function AppLayout({ children }: { children: ComponentChildren }) {
  const path = location.pathname;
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
        <NavItem
          path={path}
          item={{ href: "/users", label: "Users", icon: <UsersIcon /> }}
        />
        <a
          class={path === "/settings" ? "app-nav-item active" : "app-nav-item"}
          href="/settings"
        >
          <SettingsIcon />
          <span>Settings</span>
        </a>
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
