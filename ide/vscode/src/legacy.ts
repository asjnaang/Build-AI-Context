/** Earlier IDs of this extension. They register the same view and commands, so only one copy can run. */
export const LEGACY_EXTENSION_IDS = ["asjnaang.build-ai-context"];

export function findLegacyExtension(isInstalled: (id: string) => boolean): string | undefined {
  return LEGACY_EXTENSION_IDS.find(isInstalled);
}

export function legacyConflictMessage(id: string): string {
  return `An older copy of Build AI Context (${id}) is also installed and takes over the panel, so this version cannot start. Uninstall it, then reload the window.`;
}
