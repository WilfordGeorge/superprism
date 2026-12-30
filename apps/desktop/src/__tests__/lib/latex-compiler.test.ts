import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { compileLatex } from "@/lib/latex-compiler";
import { useSettingsStore } from "@/stores/settings-store";

/** Answers compile calls by engine: a string is an error, bytes are a PDF. */
function mockEngines(
  builtIn: string | Uint8Array,
  installed: string | Uint8Array | null,
) {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "detect_texlive") {
      return { available: installed !== null, engines: [], version: null };
    }
    const result = (args as { useTexlive: boolean }).useTexlive
      ? installed
      : builtIn;
    if (typeof result === "string") throw result;
    return result?.buffer;
  });
}

describe("compileLatex", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    useSettingsStore.setState({ compilerBackend: "tectonic" });
  });

  it("falls back to the installed LaTeX and remembers it", async () => {
    mockEngines("font error", new Uint8Array([1, 2]));
    expect(await compileLatex("/paper")).toEqual(new Uint8Array([1, 2]));
    expect(useSettingsStore.getState().compilerBackend).toBe("texlive");
  });

  it("reports the first error when both engines fail", async () => {
    mockEngines("undefined control sequence", "same mistake");
    await expect(compileLatex("/paper")).rejects.toBe(
      "undefined control sequence",
    );
    expect(useSettingsStore.getState().compilerBackend).toBe("tectonic");
  });

  it("does not retry when no other LaTeX is installed", async () => {
    mockEngines("font error", null);
    await expect(compileLatex("/paper")).rejects.toBe("font error");
    expect(invoke).toHaveBeenCalledTimes(2);
  });
});
