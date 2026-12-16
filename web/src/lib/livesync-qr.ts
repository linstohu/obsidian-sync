// Builds the link Self-hosted LiveSync imports from its settings QR code:
// `obsidian://setuplivesync?settingsQR=<payload>`. The payload is the
// plugin's `encodeAnyArray` encoding (npm `octagonal-wheels`, module
// `object`) of an array indexed by `KeyIndexOfSettings`
// (livesync-commonlib, src/common/models/setting.const.qr.ts). Unset
// positions are `undefined` and the plugin skips them, so only the
// connection is set and the person confirms the import on the device.
// Nothing here is encrypted: the QR shows the same token as the text
// fields next to it.

const QR_URI_BASE = "obsidian://setuplivesync?settingsQR=";

/** Positions in LiveSync's `KeyIndexOfSettings`. */
const INDEX = {
  remoteType: 0,
  couchDB_URI: 2,
  couchDB_USER: 3,
  couchDB_PASSWORD: 4,
  couchDB_DBNAME: 5,
} as const;

/** `RemoteTypes.REMOTE_COUCHDB` in LiveSync. */
const REMOTE_COUCHDB = "";

const STRING_PREFIX = ["V", "W", "X", "Y", "Z"];

/** `encodeAnyArray` for strings and `undefined`, the only types used here. */
export function encodeAnyArray(values: (string | undefined)[]): string {
  return values
    .map((value) => {
      if (value === undefined) return "u";
      // Lengths are UTF-16 code units, as in JavaScript's `length`.
      const length = value.length.toString(36);
      const prefix = STRING_PREFIX[length.length - 1];
      if (!prefix) throw new Error("value too long for a LiveSync QR code");
      return prefix + length + value;
    })
    .join("");
}

export type Connection = {
  server_url: string;
  database: string;
  username: string;
  password: string;
};

export function liveSyncQrLink(connection: Connection): string {
  const values: (string | undefined)[] = [];
  values[INDEX.remoteType] = REMOTE_COUCHDB;
  values[INDEX.couchDB_URI] = connection.server_url;
  values[INDEX.couchDB_USER] = connection.username;
  values[INDEX.couchDB_PASSWORD] = connection.password;
  values[INDEX.couchDB_DBNAME] = connection.database;
  // `Array.from` turns holes into `undefined` entries.
  return QR_URI_BASE + encodeURIComponent(encodeAnyArray(Array.from(values)));
}
