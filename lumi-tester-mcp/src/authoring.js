import { readFile } from "node:fs/promises";

export const AUTHORING_TOPICS = ["overview", "testcase", "flow", "commands", "examples"];

export async function readAuthoringGuide(topic = "overview") {
  if (!AUTHORING_TOPICS.includes(topic)) throw new Error(`Unknown authoring topic: ${topic}`);
  const source = await readFile(new URL("../resources/authoring-guide.md", import.meta.url), "utf8");
  const sections = source.split(/<!-- topic: ([a-z]+) -->\r?\n/);
  const index = sections.findIndex((value, index) => index % 2 === 1 && value === topic);
  if (index < 0 || !sections[index + 1]?.trim()) throw new Error(`Missing authoring section: ${topic}`);
  return `# Lumi Tester authoring: ${topic}\n\n${sections[index + 1].trim()}\n\nOther topics: ${AUTHORING_TOPICS.filter(value => value !== topic).join(", ")}. Use get_authoring_guide(topic) to read them.\n`;
}
