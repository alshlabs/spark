import { Fragment, h } from "preact";
import { CopyButton } from "../components/copy-button.tsx";
import { Dialog } from "../components/dialog.tsx";
import {
  rx,
  useInject,
  useRouteParams,
  useRouter,
  useViewModel,
} from "../libs/rx.ts";
import { BackendService, type Share } from "../services/backend.service.ts";

const errorMessage = (err: unknown) =>
  err instanceof Error ? err.message : String(err);

export class ShareViewModel {
  /** `undefined` until the first GET answers; `null` if the chat isn't shared. */
  @rx accessor share: Share | null | undefined = undefined;
  @rx accessor busy = false;
  @rx accessor error = "";
  #backend: BackendService;
  #chatId: string;

  constructor(backend: BackendService, chatId: string) {
    this.#backend = backend;
    this.#chatId = chatId;
  }

  onInit() {
    void this.#run(async () => {
      this.share = await this.#backend.conversationShare(this.#chatId);
    });
  }

  /** The full link to the shared chat. */
  get link(): string {
    return this.share ? location.origin + "/shared/" + this.share.shareId : "";
  }

  /** Shares every saved turn; keeps the link if already shared. */
  shareChat() {
    return this.#run(async () => {
      this.share = await this.#backend.shareConversation(this.#chatId);
    });
  }

  stop() {
    return this.#run(async () => {
      await this.#backend.unshareConversation(this.#chatId);
      this.share = null;
    });
  }

  async #run(task: () => Promise<void>) {
    if (this.busy) return;
    this.busy = true;
    this.error = "";
    try {
      await task();
    } catch (err) {
      this.error = errorMessage(err);
    } finally {
      this.busy = false;
    }
  }
}

/** The overlay that shares a chat, at `/share/:chatId`. */
export function Share() {
  const router = useRouter();
  const vm = useViewModel(ShareViewModel, [
    useInject(BackendService),
    useRouteParams().chatId,
  ]);
  const close = () => router.closeOutlet("overlay");
  const { share } = vm;

  return (
    <Dialog title="Share chat" small onClose={close}>
      <div className="share-form">
        {vm.error && (
          <p className="share-form-error" role="alert">
            {vm.error}
          </p>
        )}
        {share === undefined && vm.busy && <p role="status">Loading…</p>}
        {share === null && (
          <>
            <p>
              Anyone signed in who has the link can read this chat up to now,
              including attachments and tool results.
            </p>
            <div className="share-form-actions">
              <button disabled={vm.busy} onClick={() => vm.shareChat()}>
                {vm.busy ? "Creating…" : "Create link"}
              </button>
            </div>
          </>
        )}
        {share && (
          <>
            <div className="share-form-link">
              <input
                aria-label="Link"
                readOnly
                value={vm.link}
                onFocus={(e) => e.currentTarget.select()}
              />
              <CopyButton text={vm.link} />
            </div>
            <p>
              {share.turns < share.total
                ? `Shows the first ${share.turns} of ${share.total} messages and their replies.`
                : "Shows the whole chat up to now."}
            </p>
            <div className="share-form-actions">
              {share.turns < share.total && (
                <button disabled={vm.busy} onClick={() => vm.shareChat()}>
                  Update link
                </button>
              )}
              <button
                className="share-form-danger"
                disabled={vm.busy}
                onClick={() => vm.stop()}
              >
                Stop sharing
              </button>
            </div>
          </>
        )}
      </div>
    </Dialog>
  );
}
