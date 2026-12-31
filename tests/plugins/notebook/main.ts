// A page of text for each project. What a script adds is new until the user
// writes: it stands out, and a dot at the panel's name says so.

import { floon, type ProjectId } from "floon";
import { join } from "node:path";

const fileOf = (project: ProjectId) => Bun.file(join(floon.data, `${project}.md`));
/** The pages as they are now. Their files follow: the user and a script may write at the same moment. */
const pages = new Map<ProjectId, string>();
const added = new Map<ProjectId, number[]>();
/** Pages that are closed: the panel then has a button to open them. */
const closed = new Set<ProjectId>();

/** Has the page of a project in `pages`. Nothing may come between reading it there and changing it. */
async function load(project: ProjectId): Promise<void> {
  if (pages.has(project)) return;
  const file = fileOf(project);
  const text = (await file.exists()) ? await file.text() : "";
  if (!pages.has(project)) pages.set(project, text);
}

let writing: Promise<unknown> = Promise.resolve();
function write(project: ProjectId, text: string): Promise<unknown> {
  pages.set(project, text);
  return (writing = writing.then(() => Bun.write(fileOf(project), pages.get(project)!)));
}

async function mark(): Promise<void> {
  const marks = [...added].filter(([, lines]) => lines.length);
  await floon.marks(marks.map(([project]) => ({ text: "New", tone: "new", at: { panel: { view: "page", project } } })));
}

floon.view("page", async ({ project }) => {
  if (closed.has(project)) return { type: "buttons", buttons: { "Open the page": () => void closed.delete(project) } };
  await load(project);
  return [
    `${pages.get(project)!.length} characters`,
    {
      type: "editor",
      id: `page-${project}`,
      get text() {
        return pages.get(project)!;
      },
      hint: "Write something",
      markdown: true,
      new: added.get(project),
      async changed(now) {
        added.delete(project);
        await write(project, now);
        await mark();
      },
      leave: () => void closed.add(project),
    },
    {
      type: "keys",
      keys: [
        { title: "Say {lines}", key: "alt+enter", action: (lines) => `Said: ${lines.replaceAll("\n", " / ")}` },
        {
          title: "Shout {lines} to…",
          key: "ctrl+g",
          choices: [
            { title: "Ada", detail: "now", action: (lines) => `Ada: ${lines.toUpperCase()}` },
            { title: "Bob", divided: true, action: (lines) => `Bob: ${lines.toUpperCase()}` },
          ],
        },
      ],
    },
  ];
});

floon.command("add", async ({ project, texts }) => {
  if (!project) throw new Error("Choose a project first");
  const [title, text] = texts.length > 1 ? texts : [undefined, texts[0]];
  await load(project);
  const lines = [...pages.get(project)!.split("\n"), ...(title ? [title] : []), ...text!.split("\n")];
  added.set(project, [...(added.get(project) ?? []), lines.length - 1]);
  await write(project, lines.join("\n"));
  floon.refresh("page");
  await mark();
  return `Now ${lines.length} lines`;
});
