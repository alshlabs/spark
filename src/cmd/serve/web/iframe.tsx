import { PreactApp, Provider } from "./libs/rx.ts";
import { BackendService } from "./services/backend.service.ts";
import { EmbedService } from "./services/embed.service.ts";
import { ChatPage } from "./pages/chat.page.tsx";

// No router: the frame is a single page.
const backend = new BackendService();
const embed = new EmbedService(backend);
const provider = new Provider();
provider.provide(BackendService, backend);
provider.provide(EmbedService, embed);

// The app waits for the host's configuration (ctx.start()) before rendering anything.
await embed.whenConfigured;

const app = new PreactApp({ root: document.getElementById("app") });
app.use(Provider.Provider, provider);
app.mount(ChatPage);
