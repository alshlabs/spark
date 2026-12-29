import { h, type ComponentChildren } from "preact";
import { useEffect } from "preact/hooks";
import {
  useInject,
  useReactive,
  useRouteParams,
  useRouter,
} from "../libs/rx.ts";
import { ChatsService } from "../services/chats.service.ts";
import { ConfigService } from "../services/config.service.ts";
import { LiveService } from "../services/live.service.ts";
import { UserService } from "../services/user.service.ts";
import { Sidebar } from "../components/sidebar.tsx";

/** The sidebar with a page beside it. The sidebar keeps its state between pages. */
export function Layout({
  allChats,
  children,
}: {
  /** Whether the page is the list of all chats. */
  allChats?: boolean;
  children: ComponentChildren;
}) {
  const config = useReactive(useInject(ConfigService));
  const user = useReactive(useInject(UserService));
  const chats = useInject(ChatsService);
  const recents = useReactive(chats.recents);
  const live = useReactive(useInject(LiveService));
  const router = useRouter();
  const currentId = useRouteParams().id;

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || !e.shiftKey || e.altKey) return;
      if (e.key.toLowerCase() !== "p") return;
      e.preventDefault(); // the browser's print dialog
      const { href } = new URL(
        router.href({ overlay: "search" }),
        location.href,
      );
      // Opening it again would reload the page behind it.
      if (href !== location.href) navigation.navigate(href);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  return (
    <div className="layout">
      <Sidebar
        title={config.title}
        recents={recents.chats}
        error={recents.error}
        hasMore={recents.hasMore}
        loading={recents.loading}
        onShowMore={() => recents.load()}
        onPin={(id, pinned) => chats.pin(id, pinned)}
        onRename={(id, title) => chats.rename(id, title)}
        onDelete={async (id) => {
          await chats.delete(id);
          if (id === currentId)
            navigation.navigate("/", { history: "replace" });
        }}
        onShare={(id) =>
          navigation.navigate(
            router.href({ overlay: `share/${encodeURIComponent(id)}` }),
          )
        }
        currentId={currentId}
        allChats={allChats}
        userName={user.firstName}
        searchHref={router.href({ overlay: "search" })}
        settingsHref={router.href({ overlay: "settings" })}
      />
      {children}
      {live.signedOut && (
        <p className="layout-signed-out" role="alert">
          You have been signed out.
          <button onClick={() => location.reload()}>Reload</button>
        </p>
      )}
    </div>
  );
}
