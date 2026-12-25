import { api } from "./api";

/** The dictionary import in progress. It takes minutes, so it outlives the Dictionaries tab: leaving the tab doesn't stop it. */
class DictionaryImport {
  /** Name of the file being imported. */
  file = $state<string | null>(null);
  error = $state("");
  /** How many were imported since the app started; a change means the list is out of date. */
  done = $state(0);

  get busy() {
    return this.file !== null;
  }

  /** Returns whether it was imported. Does nothing while another import runs. */
  async run(language: string, file: File): Promise<boolean> {
    if (this.busy) return false;
    this.file = file.name;
    this.error = "";
    try {
      await api.importDictionary(language, file);
      this.done++;
      return true;
    } catch (e) {
      this.error = `${file.name}: ${e}`;
      return false;
    } finally {
      this.file = null;
    }
  }
}
export const dictionaryImport = new DictionaryImport();
