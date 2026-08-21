import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { basename, IMAGE_EXTENSIONS, MEDIA_EXTENSIONS, VIDEO_EXTENSIONS } from "./media";

type FolderListing = {
  files: string[];
  index: number;
};

type MoveTarget = "next" | "prev" | "first" | "last";

function samePath(a: string, b: string) {
  return a.replace(/\//g, "\\").toLowerCase() === b.replace(/\//g, "\\").toLowerCase();
}

function clampIndex(index: number, length: number) {
  if (length <= 0) return 0;
  return Math.min(Math.max(index, 0), length - 1);
}

export function useViewer() {
  const [files, setFiles] = useState<string[]>([]);
  const [index, setIndex] = useState(0);

  const filesRef = useRef(files);
  const indexRef = useRef(index);
  const refreshingRef = useRef(false);

  useEffect(() => {
    filesRef.current = files;
  }, [files]);

  useEffect(() => {
    indexRef.current = index;
  }, [index]);

  const currentPath = files[index] ?? null;

  const readFolder = useCallback(async (path: string) => {
    return invoke<FolderListing>("list_folder_media", { path });
  }, []);

  const applyListing = useCallback((listing: FolderListing, preferredPath?: string) => {
    const nextFiles = listing.files;
    const preferredIndex = preferredPath
      ? nextFiles.findIndex((file) => samePath(file, preferredPath))
      : -1;
    const nextIndex = clampIndex(
      preferredIndex >= 0 ? preferredIndex : listing.index,
      nextFiles.length,
    );

    filesRef.current = nextFiles;
    indexRef.current = nextIndex;
    setFiles(nextFiles);
    setIndex(nextIndex);
  }, []);

  const openPath = useCallback(async (path: string) => {
    const listing = await readFolder(path);
    applyListing(listing, path);
  }, [applyListing, readFolder]);

  const openDialog = useCallback(async () => {
    const selected = await open({
      multiple: false,
      filters: [
        { name: "Media", extensions: MEDIA_EXTENSIONS },
        { name: "Images", extensions: IMAGE_EXTENSIONS },
        { name: "Videos", extensions: VIDEO_EXTENSIONS },
      ],
    });

    if (typeof selected === "string") {
      await openPath(selected);
    }
  }, [openPath]);

  const refresh = useCallback(async () => {
    if (refreshingRef.current) return;

    const oldPath = filesRef.current[indexRef.current];
    if (!oldPath) return;

    refreshingRef.current = true;

    try {
      const listing = await readFolder(oldPath);
      const nextFiles = listing.files;
      const foundIndex = nextFiles.findIndex((file) => samePath(file, oldPath));
      const nextIndex = clampIndex(
        foundIndex >= 0 ? foundIndex : indexRef.current,
        nextFiles.length,
      );

      filesRef.current = nextFiles;
      indexRef.current = nextIndex;
      setFiles(nextFiles);
      setIndex(nextIndex);
    } catch {
      // Keep the current list when a removable or network folder is temporarily unavailable.
    } finally {
      refreshingRef.current = false;
    }
  }, [readFolder]);

  const move = useCallback((target: MoveTarget) => {
    const length = filesRef.current.length;
    if (length === 0) return;

    let nextIndex = indexRef.current;

    switch (target) {
      case "next":
        nextIndex = (nextIndex + 1) % length;
        break;
      case "prev":
        nextIndex = (nextIndex - 1 + length) % length;
        break;
      case "first":
        nextIndex = 0;
        break;
      case "last":
        nextIndex = length - 1;
        break;
    }

    indexRef.current = nextIndex;
    setIndex(nextIndex);
  }, []);

  useEffect(() => {
    void invoke<string | null>("startup_file")
      .then((path) => {
        if (path) return openPath(path);
        return undefined;
      })
      .catch(() => undefined);
  }, [openPath]);

  useEffect(() => {
    const refreshWhenVisible = () => {
      if (!document.hidden) void refresh();
    };

    window.addEventListener("focus", refreshWhenVisible);
    document.addEventListener("visibilitychange", refreshWhenVisible);

    return () => {
      window.removeEventListener("focus", refreshWhenVisible);
      document.removeEventListener("visibilitychange", refreshWhenVisible);
    };
  }, [refresh]);

  const currentSrc = useMemo(
    () => (currentPath ? convertFileSrc(currentPath) : null),
    [currentPath],
  );

  const first = useCallback(() => move("first"), [move]);
  const last = useCallback(() => move("last"), [move]);
  const prev = useCallback(() => move("prev"), [move]);
  const next = useCallback(() => move("next"), [move]);
  const fileName = currentPath ? basename(currentPath) : "";

  return useMemo(() => ({
    files,
    index,
    currentPath,
    currentSrc,
    fileName,
    openDialog,
    refresh,
    first,
    last,
    prev,
    next,
  }), [
    currentPath,
    currentSrc,
    fileName,
    files,
    first,
    index,
    last,
    next,
    openDialog,
    prev,
    refresh,
  ]);
}
