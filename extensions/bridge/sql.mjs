let callHost;
export function configureSQL(transport) { callHost = transport; }

export async function executeSQL(databasePath, query, options = {}) {
  if (typeof databasePath !== 'string' || !databasePath || databasePath.includes('\0')) {
    throw new TypeError('databasePath must be a non-empty local path');
  }
  if (typeof query !== 'string' || !query.trim()) throw new TypeError('SQL query required');
  if (Buffer.byteLength(query) > 65536) throw new RangeError('SQL query exceeds 64 KiB');
  try {
    return await callHost('sql_query', { databasePath, query, permissionPriming: options.permissionPriming });
  } catch (error) {
    if (error.message.startsWith('XCAST_SQL_ACCESS_DENIED:')) error.code = 'SQL_ACCESS_DENIED';
    throw error;
  }
}
