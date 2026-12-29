import { h } from "preact";
import { PreactRouter } from "./libs/rx.ts";
import { ChatsPage } from "./pages/chats.page.tsx";
import { ConversationPage } from "./pages/conversation.page.tsx";
import { HomePage } from "./pages/home.page.tsx";
import { SharedPage } from "./pages/shared.page.tsx";
import { Layout } from "./partials/layout.partial.tsx";
import { Search } from "./partials/search.partial.tsx";
import { Share } from "./partials/share.partial.tsx";
import { Settings } from "./partials/settings.partial.tsx";
import { BackendService } from "./services/backend.service.ts";
import { ChatsService } from "./services/chats.service.ts";
import { ConfigService } from "./services/config.service.ts";
import { LiveService } from "./services/live.service.ts";
import { ModelsService } from "./services/models.service.ts";
import { ToolsService } from "./services/tools.service.ts";
import { UserService } from "./services/user.service.ts";

const router = new PreactRouter({
  root: document.getElementById("root"),
});

const backend = new BackendService("/api");
router.inject(BackendService, backend);
const config = new ConfigService(backend);
void config.load();
router.inject(ConfigService, config);
const user = new UserService(backend);
void user.load();
router.inject(UserService, user);
const models = new ModelsService(backend);
models.load();
router.inject(ModelsService, models);
const tools = new ToolsService(backend);
tools.load();
router.inject(ToolsService, tools);
const chats = new ChatsService(backend, models, tools);
void chats.recents.load();
router.inject(ChatsService, chats);
const live = new LiveService(backend, chats);
void live.follow();
router.inject(LiveService, live);

router.path("/", ({ mount }) =>
  mount(
    <Layout>
      <HomePage />
    </Layout>,
  ),
);
router.path("/chats", ({ mount }) =>
  mount(
    <Layout allChats>
      <ChatsPage />
    </Layout>,
  ),
);
// The key gives each chat its own draft and scroll position.
router.path("/chats/:id", ({ mount, params }) =>
  mount(
    <Layout>
      <ConversationPage key={params.id} />
    </Layout>,
  ),
);

// The key gives each shared chat its own draft and scroll position.
router.path("/shared/:shareId", ({ mount, params }) =>
  mount(
    <Layout>
      <SharedPage key={params.shareId} />
    </Layout>,
  ),
);

// Overlays open over any page: `/(settings/tools)`.
const overlay = router.outlet("overlay", {
  root: document.getElementById("overlay"),
  default: true,
});
overlay.path("/search", ({ mount }) => mount(Search));
overlay.path("/settings/:tab?", ({ mount }) => mount(Settings));
overlay.path("/share/:chatId", ({ mount }) => mount(Share));

router.bootstrap();
