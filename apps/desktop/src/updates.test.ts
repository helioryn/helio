import { afterEach, describe, expect, it, vi } from "vitest";
import {
  checkAndroidUpdate,
  compareVersions,
  versionFromAsset,
} from "./updates";

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("update versioning", () => {
  it("compares numeric versions and ignores a leading v", () => {
    expect(compareVersions("0.2.0", "0.1.9")).toBe(1);
    expect(compareVersions("v1.0.0", "1.0.0")).toBe(0);
    expect(compareVersions("0.1.0", "0.1.1")).toBe(-1);
    expect(compareVersions("1.0.0", "1.0.0-beta")).toBe(1);
  });

  it("reads the version from an APK name or release tag", () => {
    expect(
      versionFromAsset("helio-0.2.0-android-preview-arm64.apk", "whatever"),
    ).toBe("0.2.0");
    expect(versionFromAsset("app.apk", "v0.3.1-android")).toBe("0.3.1");
    expect(versionFromAsset("app.apk", "preview")).toBeNull();
  });

  it("ignores drafts, old APKs and non-APK assets", async () => {
    const fetchMock = vi.fn(async () => ({
      ok: true,
      status: 200,
      json: async () => [
        {
          tag_name: "android-preview-old",
          name: "old",
          body: "",
          draft: false,
          prerelease: true,
          published_at: "2026-01-01T00:00:00Z",
          assets: [
            {
              name: "helio-0.1.0-android-preview-arm64.apk",
              browser_download_url: "https://example.test/old.apk",
              size: 10,
            },
          ],
        },
        {
          tag_name: "android-preview-new",
          name: "new",
          body: "Fixes",
          draft: false,
          prerelease: true,
          published_at: "2026-02-01T00:00:00Z",
          assets: [
            {
              name: "helio-0.2.0-android-preview-arm64.apk",
              browser_download_url: "https://example.test/new.apk",
              size: 20,
            },
            {
              name: "helio-0.2.0-android-preview-arm64.apk.sha256",
              browser_download_url: "https://example.test/hash",
              size: 1,
            },
          ],
        },
        {
          tag_name: "draft",
          name: "draft",
          body: "",
          draft: true,
          prerelease: false,
          published_at: "2026-03-01T00:00:00Z",
          assets: [
            {
              name: "helio-9.9.9-android-preview-arm64.apk",
              browser_download_url: "https://example.test/draft.apk",
              size: 30,
            },
          ],
        },
      ],
    }));
    vi.stubGlobal("fetch", fetchMock);

    const update = await checkAndroidUpdate("0.1.0");
    expect(update?.version).toBe("0.2.0");
    expect(update?.url).toBe("https://example.test/new.apk");
    expect(fetchMock).toHaveBeenCalledOnce();
  });

  it("returns null when no APK is newer", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => ({
        ok: true,
        status: 200,
        json: async () => [
          {
            tag_name: "v0.1.0",
            name: "current",
            body: "",
            draft: false,
            prerelease: false,
            published_at: "2026-01-01T00:00:00Z",
            assets: [
              {
                name: "helio-0.1.0-android-preview-arm64.apk",
                browser_download_url: "https://example.test/current.apk",
                size: 10,
              },
            ],
          },
        ],
      })),
    );
    expect(await checkAndroidUpdate("0.1.0")).toBeNull();
  });

  it("surfaces a GitHub error instead of pretending to be current", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => ({ ok: false, status: 503, json: async () => ({}) })),
    );
    await expect(checkAndroidUpdate("0.1.0")).rejects.toThrow("503");
  });
});
