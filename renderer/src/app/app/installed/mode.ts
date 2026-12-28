// Only the offline bundler provides this compile-time flag. Neither Next
// nor the original installed web renderer needs a browser process shim.
declare const NUTRITERM_LOCAL_DIARY: boolean;
export const localDiary =
  typeof NUTRITERM_LOCAL_DIARY !== "undefined" && NUTRITERM_LOCAL_DIARY;
