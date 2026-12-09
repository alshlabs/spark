import { PreactRouter } from "@alshdavid/rx";
import { AccountPage } from "./pages/account.page.tsx";
import { DashboardPage } from "./pages/dashboard.page.tsx";
import { EmbedPromptPage, EmbedWorkflowPage } from "./pages/embed.page.tsx";
import { LoginPage } from "./pages/login.page.tsx";
import { NewTaskPage } from "./pages/new-task.page.tsx";
import { RunPage } from "./pages/run.page.tsx";
import { SettingsPage } from "./pages/settings.page.tsx";
import { SkillNewPage, SkillPage } from "./pages/skill-form.page.tsx";
import { SkillsPage } from "./pages/skills.page.tsx";
import { SystemPromptPage } from "./pages/system-prompt.page.tsx";
import {
  SystemPromptEditPage,
  SystemPromptNewPage,
} from "./pages/system-prompt-form.page.tsx";
import { SystemPromptsPage } from "./pages/system-prompts.page.tsx";
import { UsersPage } from "./pages/users.page.tsx";
import { UserNewPage, UserPage } from "./pages/user-form.page.tsx";
import { WorkflowNewPage, WorkflowPage } from "./pages/workflow-form.page.tsx";
import { WorkflowRunPage } from "./pages/workflow-run.page.tsx";
import { WorkflowsPage } from "./pages/workflows.page.tsx";
const router = new PreactRouter({
  root: document.getElementById("root"),
});

router.path("/", ({ mount }) => mount(DashboardPage));
router.path("/new", ({ mount }) => mount(NewTaskPage));
router.path("/prompt/:id", ({ mount }) => mount(RunPage));
router.path("/skills", ({ mount }) => mount(SkillsPage));
router.path("/skills/new", ({ mount }) => mount(SkillNewPage));
router.path("/skills/:id", ({ mount }) => mount(SkillPage));
router.path("/system-prompts", ({ mount }) => mount(SystemPromptsPage));
router.path("/system-prompts/new", ({ mount }) => mount(SystemPromptNewPage));
router.path("/system-prompts/:id", ({ mount }) => mount(SystemPromptPage));
router.path("/system-prompts/:id/edit", ({ mount }) =>
  mount(SystemPromptEditPage),
);
router.path("/workflows", ({ mount }) => mount(WorkflowsPage));
router.path("/workflows/new", ({ mount }) => mount(WorkflowNewPage));
router.path("/workflows/:id", ({ mount }) => mount(WorkflowPage));
router.path("/workflow-runs/:id", ({ mount }) => mount(WorkflowRunPage));
router.path("/embed/prompts/:id", ({ mount }) => mount(EmbedPromptPage));
router.path("/embed/workflows/:id", ({ mount }) => mount(EmbedWorkflowPage));
router.path("/login", ({ mount }) => mount(LoginPage));
router.path("/account", ({ mount }) => mount(AccountPage));
router.path("/users", ({ mount }) => mount(UsersPage));
router.path("/users/new", ({ mount }) => mount(UserNewPage));
router.path("/users/:id", ({ mount }) => mount(UserPage));
router.path("/settings", ({ mount }) => mount(SettingsPage));

router.bootstrap();
