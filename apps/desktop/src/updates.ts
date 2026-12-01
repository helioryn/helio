import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { openUrl } from "@tauri-apps/plugin-opener";

export interface AndroidUpdate {
  version: string;
  url: string;
  notes: string;
  publishedAt: string;
  size: number;
}

interface GithubAsset {
  name: string;
  browser_download_url: string;
  size: number;
}

interface GithubRelease {
  tag_name: string;
  name: string | null;
  body: string | null;
  draft: boolean;
  prerelease: boolean;
  published_at: string;
  assets: GithubAsset[];
}

/** Numeric semver comparison; a release is newer only when it is actually newer. */
export function compareVersions(a: string, b: string): number {
  const parse = (value: string) => {
    const clean = value.trim().replace(/^v/i, "");
    const [core, pre] = clean.split("-", 2);
    const numbers = core.split(".").map((part) => {
      const n = Number.parseInt(part, 10);
      return Number.isFinite(n) ? n : 0;
    });
    return { numbers, pre: pre ?? "" };
  };
  const left = parse(a);
  const right = parse(b);
  for (let i = 0; i < 3; i += 1) {
    const diff = (left.numbers[i] ?? 0) - (right.numbers[i] ?? 0);
    if (diff !== 0) return diff > 0 ? 1 : -1;
  }
  if (left.pre === right.pre) return 0;
  if (!left.pre) return 1;
  if (!right.pre) return -1;
  return left.pre > right.pre ? 1 : -1;
}

export function versionFromAsset(name: string, tag: string): string | null {
  const asset = name.match(/helio-(\d+\.\d+\.\d+)-android/i);
  if (asset) return asset[1];
  const release = tag.match(/^v?(\d+\.\d+\.\d+)/i);
  return release ? release[1] : null;
}

/**
 * Android builds are sideloaded, so there is no store updater. Find the newest
 * APK on the public release feed and hand the URL to the system downloader.
 * The user approves the install; Helio never silently replaces its own APK.
 */
export async function checkAndroidUpdate(
  currentVersion: string,
): Promise<AndroidUpdate | null> {
  const response = await fetch(
    "https://api.github.com/repos/helioryn/helio/releases?per_page=30",
    { headers: { Accept: "application/vnd.github+json" } },
  );
  if (!response.ok) {
    throw new Error(`GitHub returned ${response.status}`);
  }
  const releases = (await response.json()) as GithubRelease[];
  let best: AndroidUpdate | null = null;
  for (const release of releases) {
    if (release.draft) continue;
    for (const asset of release.assets) {
      if (!asset.name.toLowerCase().endsWith(".apk")) continue;
      const version = versionFromAsset(asset.name, release.tag_name);
      if (!version) continue;
      if (compareVersions(version, currentVersion) <= 0) continue;
      if (best && compareVersions(version, best.version) <= 0) continue;
      best = {
        version,
        url: asset.browser_download_url,
        notes: release.body ?? release.name ?? "",
        publishedAt: release.published_at,
        size: asset.size,
      };
    }
  }
  return best;
}

export async function downloadAndroidUpdate(update: AndroidUpdate): Promise<void> {
  await openUrl(update.url);
}

/** Desktop updater: signed manifest, verified by the Tauri public key. */
export async function checkDesktopUpdate(): Promise<Update | null> {
  return check();
}

export async function installDesktopUpdate(
  update: Update,
  onProgress: (done: number, total: number) => void,
): Promise<void> {
  let downloaded = 0;
  let total = 0;
  await update.downloadAndInstall((event) => {
    if (event.event === "Started") {
      total = event.data.contentLength ?? 0;
      onProgress(0, total);
    } else if (event.event === "Progress") {
      downloaded += event.data.chunkLength;
      onProgress(downloaded, total);
    }
  });
  await relaunch();
}
