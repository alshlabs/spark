import { h } from "preact";
import { useEffect, useState } from "preact/hooks";
import { useRouteParams } from "@alshdavid/rx";
import { unzipSync } from "fflate";
import { createSkill, deleteSkill, getSkill, updateSkill } from "../api.ts";
import type { Skill } from "../api.ts";
import { AppLayout, PageHeader } from "../components/app-layout.tsx";
import {
  ChevronIcon,
  FileIcon,
  FileTextIcon,
  FolderIcon,
  FolderOpenIcon,
  PlusIcon,
  SkillsIcon,
  XIcon,
} from "../components/icons.tsx";

const SKILL_MD = "SKILL.md";

export function SkillNewPage() {
  return (
    <SkillForm
      title="New Skill"
      cancelHref="/skills"
      save={async (skill) => {
        await createSkill(skill);
        navigation.navigate("/skills");
      }}
    />
  );
}

export function SkillPage() {
  const { id } = useRouteParams();
  const [skill, setSkill] = useState<Skill>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    getSkill(id)
      .then(setSkill)
      .catch((e: Error) => setError(e.message));
  }, [id]);

  async function remove() {
    if (!confirm(`Delete the skill "${skill?.name ?? id}"?`)) {
      return;
    }
    try {
      await deleteSkill(id);
      navigation.navigate("/skills");
    } catch (e) {
      setError((e as Error).message);
    }
  }

  return (
    <SkillForm
      key={skill?.id}
      title={skill?.name ?? "Skill"}
      initial={skill}
      ready={skill !== undefined}
      loadError={error}
      remove={remove}
      save={async (fields) => setSkill(await updateSkill(id, fields))}
    />
  );
}

type Folder = { folders: Map<string, Folder>; files: string[] };

function buildTree(paths: string[]): Folder {
  const root: Folder = { folders: new Map(), files: [] };
  for (const path of paths) {
    const parts = path.split("/");
    let folder = root;
    for (const part of parts.slice(0, -1)) {
      let child = folder.folders.get(part);
      if (!child) {
        child = { folders: new Map(), files: [] };
        folder.folders.set(part, child);
      }
      folder = child;
    }
    folder.files.push(path);
  }
  return root;
}

/** Why `path` cannot be added next to `paths`, or undefined when it can. */
function invalidPath(path: string, paths: string[]): string | undefined {
  if (
    path.split("/").some((part) => part === "" || part === "." || part === "..")
  ) {
    return 'Use a relative path without empty, "." or ".." segments.';
  }
  if (paths.includes(path)) {
    return `${path} already exists.`;
  }
  if (
    paths.some(
      (other) => other.startsWith(`${path}/`) || path.startsWith(`${other}/`),
    )
  ) {
    return `${path} clashes with an existing file or folder.`;
  }
  return undefined;
}

/** Text files of a skill zip without a folder wrapping all of them, and that folder's name. */
function readSkillZip(data: Uint8Array): {
  files: Record<string, string>;
  folder?: string;
} {
  const decoder = new TextDecoder("utf-8", { fatal: true });
  const entries = Object.entries(unzipSync(data)).filter(
    ([path]) =>
      !path.endsWith("/") &&
      !path.startsWith("__MACOSX/") &&
      path.split("/").pop() !== ".DS_Store",
  );
  const first = entries[0]?.[0].split("/")[0];
  const folder =
    first !== undefined &&
    entries.every(([path]) => path.startsWith(`${first}/`))
      ? first
      : undefined;
  const files: Record<string, string> = {};
  for (const [path, bytes] of entries) {
    const relative =
      folder === undefined ? path : path.slice(folder.length + 1);
    try {
      files[relative] = decoder.decode(bytes);
    } catch {
      throw new Error(
        `${relative} is not a UTF-8 text file. Skills can only hold text files.`,
      );
    }
  }
  if (!(SKILL_MD in files)) {
    throw new Error(`The zip has no ${SKILL_MD}.`);
  }
  return { files, folder };
}

/**
 * Name and files of a skill, with Cancel (given `cancelHref`) or Delete (given `remove`) and Save in
 * the title bar. Save is enabled once `ready` and something changed since `initial` or the last save.
 */
function SkillForm({
  title,
  cancelHref,
  initial,
  ready = true,
  loadError,
  remove,
  save,
}: {
  title: string;
  cancelHref?: string;
  initial?: Skill;
  ready?: boolean;
  loadError?: string;
  remove?: () => void;
  save: (skill: {
    name: string;
    files: Record<string, string>;
  }) => Promise<void>;
}) {
  const [name, setName] = useState(initial?.name ?? "");
  const [files, setFiles] = useState<Record<string, string>>(
    initial?.files ?? { [SKILL_MD]: "" },
  );
  const [savedState, setSavedState] = useState(JSON.stringify({ name, files }));
  const [selected, setSelected] = useState(SKILL_MD);
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string>();

  const current = JSON.stringify({ name, files });
  const supporting = Object.keys(files)
    .filter((path) => path !== SKILL_MD)
    .sort();

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    setSaving(true);
    try {
      await save({ name, files });
      setSavedState(current);
      setError(undefined);
    } catch (e) {
      setError((e as Error).message);
    }
    setSaving(false);
  }

  function addFile() {
    const path = prompt("File path, e.g. scripts/run.sh")?.trim();
    if (!path) {
      return;
    }
    const problem = invalidPath(path, Object.keys(files));
    if (problem) {
      alert(problem);
      return;
    }
    setFiles({ ...files, [path]: "" });
    setSelected(path);
  }

  async function uploadZip(file: File) {
    let zip;
    try {
      zip = readSkillZip(new Uint8Array(await file.arrayBuffer()));
    } catch (e) {
      setError(`Unable to read ${file.name}: ${(e as Error).message}`);
      return;
    }
    const empty = Object.values(files).every((content) => content === "");
    if (
      !empty &&
      !confirm(
        `Replace every file of this skill with the contents of ${file.name}?`,
      )
    ) {
      return;
    }
    setFiles(zip.files);
    setSelected(SKILL_MD);
    setCollapsed(new Set());
    setError(undefined);
    if (!name && zip.folder) {
      setName(zip.folder);
    }
  }

  function removeFile(path: string) {
    if (!confirm(`Remove ${path}?`)) {
      return;
    }
    const { [path]: _, ...rest } = files;
    setFiles(rest);
    if (selected === path) {
      setSelected(SKILL_MD);
    }
  }

  function toggleFolder(path: string) {
    const next = new Set(collapsed);
    if (!next.delete(path)) {
      next.add(path);
    }
    setCollapsed(next);
  }

  function fileRow(
    path: string,
    label: string,
    depth: number,
    removable: boolean,
  ) {
    return (
      <li key={path}>
        <div
          class={
            selected === path ? "skill-tree-row selected" : "skill-tree-row"
          }
          style={{ paddingLeft: `${10 + depth * 12}px` }}
          onClick={() => setSelected(path)}
        >
          {path === SKILL_MD ? <FileTextIcon /> : <FileIcon />}
          <span class="skill-tree-name">{label}</span>
          {removable && (
            <button
              type="button"
              class="skill-tree-remove"
              title={`Remove ${path}`}
              onClick={(e) => {
                e.stopPropagation();
                removeFile(path);
              }}
            >
              <XIcon />
            </button>
          )}
        </div>
      </li>
    );
  }

  function folderRows(
    folder: Folder,
    prefix: string,
    depth: number,
  ): h.JSX.Element[] {
    const rows: h.JSX.Element[] = [];
    for (const [part, child] of [...folder.folders].sort(([a], [b]) =>
      a.localeCompare(b),
    )) {
      const path = `${prefix}${part}`;
      const open = !collapsed.has(path);
      rows.push(
        <li key={`${path}/`}>
          <div
            class="skill-tree-row"
            style={{ paddingLeft: `${depth * 12}px` }}
            onClick={() => toggleFolder(path)}
          >
            <span
              class={open ? "skill-tree-chevron" : "skill-tree-chevron closed"}
            >
              <ChevronIcon />
            </span>
            {open ? <FolderOpenIcon /> : <FolderIcon />}
            <span class="skill-tree-name">{part}</span>
          </div>
        </li>,
      );
      if (open) {
        rows.push(...folderRows(child, `${path}/`, depth + 1));
      }
    }
    for (const path of folder.files) {
      rows.push(fileRow(path, path.slice(prefix.length), depth + 1, true));
    }
    return rows;
  }

  return (
    <AppLayout>
      <PageHeader icon={<SkillsIcon />} title={title}>
        <div class="page-header-actions">
          <label class="button">
            Upload zip
            <input
              type="file"
              accept=".zip,application/zip"
              hidden
              disabled={!ready}
              onChange={(e) => {
                const file = e.currentTarget.files?.[0];
                e.currentTarget.value = "";
                if (file) {
                  uploadZip(file);
                }
              }}
            />
          </label>
          {cancelHref && (
            <a class="button" href={cancelHref}>
              Cancel
            </a>
          )}
          {remove && (
            <button
              class="button danger write-only"
              type="button"
              disabled={!ready}
              onClick={remove}
            >
              Delete
            </button>
          )}
          <button
            class="button primary write-only"
            type="submit"
            form="skill-form"
            disabled={saving || !ready || current === savedState}
          >
            {saving ? "Saving…" : "Save"}
          </button>
        </div>
      </PageHeader>
      <form id="skill-form" class="page-skill-form" onSubmit={submit}>
        {(error ?? loadError) && (
          <p class="banner error">{error ?? loadError}</p>
        )}
        <div class="skill-editor">
          <aside class="skill-files">
            <label class="skill-files-label" for="skill-name">
              Name
            </label>
            <input
              id="skill-name"
              disabled={!ready}
              class="skill-name"
              required
              pattern="[a-z0-9\-]{1,64}"
              title="1 to 64 lowercase letters, digits or '-'"
              placeholder="my-skill"
              value={name}
              onInput={(e) => setName(e.currentTarget.value)}
            />
            <span class="skill-files-label">Main file</span>
            <ul class="skill-tree">{fileRow(SKILL_MD, SKILL_MD, 0, false)}</ul>
            <span class="skill-files-label">
              Supporting {supporting.length}
            </span>
            <ul class="skill-tree">
              {folderRows(buildTree(supporting), "", 0)}
            </ul>
            <button
              type="button"
              class="skill-new-file"
              disabled={!ready}
              onClick={addFile}
            >
              <PlusIcon />
              New file
            </button>
          </aside>
          <div class="skill-file">
            <div class="skill-file-path">{selected}</div>
            <textarea
              key={selected}
              class="skill-file-content"
              disabled={!ready}
              spellcheck={false}
              placeholder={
                selected.endsWith(".md")
                  ? "Write markdown content..."
                  : "Write file content..."
              }
              value={files[selected] ?? ""}
              onInput={(e) =>
                setFiles({ ...files, [selected]: e.currentTarget.value })
              }
            />
          </div>
        </div>
      </form>
    </AppLayout>
  );
}
