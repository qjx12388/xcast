// FilePicker grants are host-mediated because Node's permission model has no
// runtime grant API. The host remains the only process that opens the file.
import { createRequire } from 'node:module';

// The resolve hook replaces the `fs` namespace for extension code. Keep the
// non-read operations backed by Node's permission-checked implementation so
// extension storage and normal SDK bookkeeping continue to work.
const nativeFs = createRequire(import.meta.url)('node:fs');

function callbackResult(path, options) {
  const encoding = typeof options === 'string' ? options : options?.encoding;
  return globalThis.__xcastReadSelectedFile(path, encoding);
}

export function readFile(path, options, callback) {
  if (typeof options === 'function') {
    callback = options;
    options = undefined;
  }
  const promise = callbackResult(path, options);
  if (typeof callback === 'function') {
    promise.then(value => callback(null, value), error => callback(error));
    return;
  }
  return promise;
}

export const promises = Object.freeze({ readFile: callbackResult });
// Synchronous reads retain Node's normal permission boundary (extension and
// storage roots only). A FilePicker-granted external path must use async
// readFile; synchronous calls are intentionally not host round-trips.
export const readFileSync = nativeFs.readFileSync.bind(nativeFs);
export const writeFileSync = nativeFs.writeFileSync.bind(nativeFs);
export const mkdirSync = nativeFs.mkdirSync.bind(nativeFs);
export const renameSync = nativeFs.renameSync.bind(nativeFs);
export const lstatSync = nativeFs.lstatSync.bind(nativeFs);
export const realpathSync = nativeFs.realpathSync.bind(nativeFs);
export const existsSync = nativeFs.existsSync.bind(nativeFs);
export const statSync = nativeFs.statSync.bind(nativeFs);
export const unlinkSync = nativeFs.unlinkSync.bind(nativeFs);
export default Object.freeze({ readFile, readFileSync, promises, writeFileSync, mkdirSync, renameSync, lstatSync, realpathSync, existsSync, statSync, unlinkSync });
