// Generated from web/openapi.json by `pnpm gen:api`. Do not edit.

export interface paths {
    "/api/admins": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_admins"];
        put?: never;
        post: operations["create_admin"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/admins/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["delete_admin"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/alerts": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_alerts"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/alerts/{id}/ack": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["ack_alert"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/audit": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["audit"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/auth/login": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["login"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/auth/logout": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["logout"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/auth/me": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["current"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/auth/password": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["change_password"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/auth/reauth": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["reauth"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/auth/sessions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["sessions"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/auth/sessions/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["revoke_session"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/backup/reminder/dismiss": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /** Dismisses a due backup reminder for one interval (docs/06 §3.1). */
        post: operations["dismiss_backup_reminder"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/devices": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_devices"];
        put?: never;
        post: operations["create_device"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/devices/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_device"];
        put?: never;
        post?: never;
        delete: operations["delete_device"];
        options?: never;
        head?: never;
        patch: operations["update_device"];
        trace?: never;
    };
    "/api/devices/{id}/rotate-token": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["rotate_device_token"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/events": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        /**
         * `GET /api/events`. Sends `resync` when the position in `Last-Event-ID`
         *     cannot be replayed (restart, or too far behind).
         */
        get: operations["stream"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/overview": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["overview"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/security/lockouts": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["lockouts"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/security/lockouts/{key}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post?: never;
        delete: operations["clear_lockout"];
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/system": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["system"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/system/check": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        /**
         * Starts a full reconciliation pass and reports the current state; the
         *     pass itself runs in the background.
         */
        post: operations["system_check"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/users": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_users"];
        put?: never;
        post: operations["create_user"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/users/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_user"];
        put?: never;
        post?: never;
        delete: operations["delete_user"];
        options?: never;
        head?: never;
        patch: operations["update_user"];
        trace?: never;
    };
    "/api/vaults": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["list_vaults"];
        put?: never;
        post: operations["create_vault"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/vaults/{id}": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["get_vault"];
        put?: never;
        post?: never;
        delete: operations["delete_vault"];
        options?: never;
        head?: never;
        patch: operations["update_vault"];
        trace?: never;
    };
    "/api/vaults/{id}/compact": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["compact_vault"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/vaults/{id}/reconcile": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["reconcile_vault"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/vaults/{id}/reset": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["reset_vault"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/vaults/{id}/storage-accounts": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get: operations["storage_accounts"];
        put?: never;
        post?: never;
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/api/vaults/{id}/storage-accounts/{account_id}/rotate": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["rotate_storage_account"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
}
export type webhooks = Record<string, never>;
export interface components {
    schemas: {
        /** @enum {string} */
        AccessField: "read_write" | "read_only";
        AdminRow: {
            /** Format: int64 */
            created_at: number;
            id: string;
            /** Format: int64 */
            last_login_at?: number | null;
            must_change_password: boolean;
            username: string;
        };
        AlertRow: {
            /** Format: int64 */
            acked_at?: number | null;
            acked_by?: string | null;
            /** Format: int64 */
            count: number;
            /** Format: int64 */
            first_at: number;
            id: string;
            kind: string;
            /** Format: int64 */
            last_at: number;
            message: string;
            /** Format: int64 */
            resolved_at?: number | null;
            severity: string;
            target_id?: string | null;
            target_kind?: string | null;
        };
        AuditRow: {
            action: string;
            actor_id?: string | null;
            actor_kind: string;
            /** @description JSON text. */
            detail?: string | null;
            id: string;
            ip?: string | null;
            request_id?: string | null;
            target_id?: string | null;
            target_kind?: string | null;
            /** Format: int64 */
            ts: number;
        };
        /** @description `backup` in the overview and system views. */
        BackupStatus: {
            /** @description Whether to remind administrators now. */
            due: boolean;
            /**
             * Format: int64
             * @description The last successful backup (ms), `null` if there has been none.
             */
            last_at?: number | null;
            /**
             * Format: int64
             * @description `storage.backup_reminder` in days; 0 when the reminder is off.
             */
            reminder_days: number;
        };
        /** @description The breaker as the admin plane shows it. */
        BreakerView: {
            /**
             * Format: int32
             * @description Openings in a row without a successful probe.
             */
            level: number;
            /** @description `closed`, `open` or `half_open`. */
            state: string;
            /**
             * Format: int64
             * @description While open: when the next probe is allowed, in ms since the epoch.
             */
            until?: number | null;
        };
        /** @description What a person enters in Self-hosted LiveSync. Returned once only. */
        Connection: {
            database: string;
            password: string;
            server_url: string;
            username: string;
        };
        CouchStatus: {
            minimum_version: string;
            /** @description Node settings the reconciler maintains; `null` when unreachable. */
            node_config?: components["schemas"]["NodeCheck"][] | null;
            reachable: boolean;
            version?: string | null;
            version_supported?: boolean | null;
        };
        CreateAdminBody: {
            /** @description Omit to generate one; the new administrator must change it. */
            password?: string | null;
            username: string;
        };
        CreateDeviceBody: {
            access?: components["schemas"]["AccessField"] | null;
            /** @description Omit to derive one from the user and device names. */
            login?: string | null;
            name: string;
            /** @description `iphone`, `ipad`, `android`, `mac`, `windows`, `linux` or `other`. */
            platform?: string | null;
            vault_id: string;
        };
        CreateUserBody: {
            display_name?: string | null;
            name: string;
            note?: string | null;
        };
        CreateVaultBody: {
            name: string;
            user_id: string;
        };
        CreatedAdmin: {
            admin: components["schemas"]["AdminRow"];
            /** @description Present only when generated; shown once. */
            generated_password?: string | null;
        };
        CurrentSession: {
            /** Format: int64 */
            created_at: number;
            id: string;
            /**
             * Format: int64
             * @description Until when sensitive operations need no password; `null` if expired.
             */
            reauth_until?: number | null;
        };
        DeleteVaultBody: {
            /** @description Must repeat the vault's name. */
            confirm_name: string;
        };
        DeviceCounts: {
            /** Format: int64 */
            active: number;
            /** Format: int64 */
            disabled: number;
            /**
             * Format: int64
             * @description Devices that never connected.
             */
            never_seen: number;
            /** Format: int64 */
            online: number;
            /** Format: int64 */
            total: number;
        };
        DeviceSummary: {
            access: string;
            /** Format: int64 */
            created_at: number;
            /** Format: int64 */
            first_seen_at?: number | null;
            id: string;
            last_ip?: string | null;
            /** Format: int64 */
            last_seen_at?: number | null;
            last_user_agent?: string | null;
            login: string;
            name: string;
            platform?: string | null;
            status: string;
            /** Format: int64 */
            token_rotated_at: number;
            user_id: string;
            user_name: string;
            vault_id: string;
            vault_name: string;
        };
        DeviceView: components["schemas"]["DeviceSummary"] & {
            online: boolean;
        };
        DeviceWithConnection: {
            connection: components["schemas"]["Connection"];
            device: components["schemas"]["DeviceView"];
        };
        /** @description The error envelope, as documented in the OpenAPI specification. */
        ErrorBody: {
            error: components["schemas"]["ErrorDetail"];
        };
        ErrorDetail: {
            /** @description Stable code the console localises, e.g. `invalid_credentials`. */
            code: string;
            details: unknown;
            /** @description English, for troubleshooting only. */
            message: string;
        };
        Health: {
            control_store: string;
            couchdb: string;
            not_ready?: components["schemas"]["NotReady"] | null;
        };
        LockoutView: {
            /** @description `admin_login:<ip>`. */
            key: string;
            /** Format: int32 */
            level: number;
            /** Format: int64 */
            until: number;
        };
        LoginBody: {
            password: string;
            username: string;
        };
        Me: {
            id: string;
            must_change_password: boolean;
            session: components["schemas"]["CurrentSession"];
            username: string;
        };
        NodeCheck: {
            actual?: string | null;
            expected: string;
            key: string;
            ok: boolean;
            section: string;
        };
        /** @description Why obsync is not ready yet. */
        NotReady: {
            /** @description Stable code for the console, e.g. `couchdb_name_resolution`. */
            code: string;
            /** @description The next step in English, when there is one. */
            hint?: string | null;
            /**
             * @description The cause in English, e.g. "the host name `couchdb` cannot be
             *     resolved".
             */
            message: string;
        };
        Overview: {
            /** @description The backup reminder (docs/06 §3.1). */
            backup: components["schemas"]["BackupStatus"];
            /** @description The sync plane's circuit breaker. */
            breaker: components["schemas"]["BreakerView"];
            devices: components["schemas"]["DeviceCounts"];
            health: components["schemas"]["Health"];
            online_devices: components["schemas"]["DeviceView"][];
            /** Format: int64 */
            unacknowledged_alerts: number;
            vaults: components["schemas"]["VaultCounts"];
        };
        /** @description One page of a list in creation order; `next_cursor` continues it. */
        Page_AdminRow: {
            items: {
                /** Format: int64 */
                created_at: number;
                id: string;
                /** Format: int64 */
                last_login_at?: number | null;
                must_change_password: boolean;
                username: string;
            }[];
            next_cursor?: string | null;
        };
        /** @description One page of a list in creation order; `next_cursor` continues it. */
        Page_AlertRow: {
            items: {
                /** Format: int64 */
                acked_at?: number | null;
                acked_by?: string | null;
                /** Format: int64 */
                count: number;
                /** Format: int64 */
                first_at: number;
                id: string;
                kind: string;
                /** Format: int64 */
                last_at: number;
                message: string;
                /** Format: int64 */
                resolved_at?: number | null;
                severity: string;
                target_id?: string | null;
                target_kind?: string | null;
            }[];
            next_cursor?: string | null;
        };
        /** @description One page of a list in creation order; `next_cursor` continues it. */
        Page_AuditRow: {
            items: {
                action: string;
                actor_id?: string | null;
                actor_kind: string;
                /** @description JSON text. */
                detail?: string | null;
                id: string;
                ip?: string | null;
                request_id?: string | null;
                target_id?: string | null;
                target_kind?: string | null;
                /** Format: int64 */
                ts: number;
            }[];
            next_cursor?: string | null;
        };
        /** @description One page of a list in creation order; `next_cursor` continues it. */
        Page_DeviceView: {
            items: (components["schemas"]["DeviceSummary"] & {
                online: boolean;
            })[];
            next_cursor?: string | null;
        };
        /** @description One page of a list in creation order; `next_cursor` continues it. */
        Page_UserSummary: {
            items: {
                /** Format: int64 */
                created_at: number;
                /** Format: int64 */
                devices: number;
                display_name: string;
                id: string;
                name: string;
                note?: string | null;
                status: string;
                /** Format: int64 */
                updated_at: number;
                /** Format: int64 */
                vaults: number;
            }[];
            next_cursor?: string | null;
        };
        /** @description One page of a list in creation order; `next_cursor` continues it. */
        Page_VaultView: {
            items: (components["schemas"]["VaultSummary"] & {
                stats?: components["schemas"]["VaultStats"] | null;
            })[];
            next_cursor?: string | null;
        };
        PasswordBody: {
            current_password: string;
            new_password: string;
        };
        ReauthBody: {
            password: string;
        };
        SessionView: {
            /** Format: int64 */
            created_at: number;
            current: boolean;
            id: string;
            ip: string;
            /** Format: int64 */
            last_seen_at: number;
            user_agent?: string | null;
        };
        /** @enum {string} */
        StatusField: "active" | "disabled";
        /** @description A storage account as the admin plane shows it; never the password. */
        StorageAccountView: {
            /** Format: int64 */
            created_at: number;
            /** Format: int64 */
            devices: number;
            id: string;
            replaces?: string | null;
            /** Format: int64 */
            retire_after?: number | null;
            /**
             * Format: int64
             * @description When this account took over from the one it replaced.
             */
            rotated_at?: number | null;
            /**
             * @description `active`, `pending` (rotation underway) or `retiring` (replaced;
             *     removed after `retire_after`).
             */
            state: string;
            username: string;
        };
        SystemView: {
            backup?: components["schemas"]["BackupStatus"] | null;
            config: unknown;
            couchdb: components["schemas"]["CouchStatus"];
            not_ready?: components["schemas"]["NotReady"] | null;
            version: string;
        };
        UpdateDeviceBody: {
            access?: components["schemas"]["AccessField"] | null;
            name?: string | null;
            status?: components["schemas"]["StatusField"] | null;
        };
        UpdateUserBody: {
            display_name?: string | null;
            note?: string | null;
            status?: components["schemas"]["StatusField"] | null;
        };
        UpdateVaultBody: {
            name?: string | null;
            state?: components["schemas"]["VaultStateField"] | null;
        };
        UserSummary: {
            /** Format: int64 */
            created_at: number;
            /** Format: int64 */
            devices: number;
            display_name: string;
            id: string;
            name: string;
            note?: string | null;
            status: string;
            /** Format: int64 */
            updated_at: number;
            /** Format: int64 */
            vaults: number;
        };
        VaultCounts: {
            /** Format: int64 */
            deleting: number;
            /** Format: int64 */
            disabled: number;
            /**
             * Format: int64
             * @description Vaults whose last reconciliation failed.
             */
            failing: number;
            /** Format: int64 */
            provisioning: number;
            /** Format: int64 */
            ready: number;
            /** Format: int64 */
            resetting: number;
            /** Format: int64 */
            total: number;
        };
        /** @enum {string} */
        VaultStateField: "ready" | "disabled";
        /**
         * @description CouchDB figures for a vault; absent while it has no database or when
         *     CouchDB cannot be reached.
         */
        VaultStats: {
            /**
             * Format: int64
             * @description Bytes of live data.
             */
            active_size?: number | null;
            /** @description Compaction is in progress. */
            compact_running?: boolean | null;
            /** Format: int64 */
            doc_count?: number | null;
            /** Format: int64 */
            doc_del_count?: number | null;
            /**
             * Format: int64
             * @description Bytes on disk, including old revisions until compaction.
             */
            file_size?: number | null;
        };
        VaultSummary: {
            couch_db: string;
            /** Format: int64 */
            created_at: number;
            /** Format: int64 */
            devices: number;
            id: string;
            last_error?: string | null;
            /** Format: int64 */
            last_reconciled_at?: number | null;
            name: string;
            state: string;
            /** Format: int64 */
            updated_at: number;
            user_id: string;
            user_name: string;
        };
        VaultView: components["schemas"]["VaultSummary"] & {
            stats?: components["schemas"]["VaultStats"] | null;
        };
    };
    responses: never;
    parameters: never;
    requestBodies: never;
    headers: never;
    pathItems: never;
}
export type $defs = Record<string, never>;
export interface operations {
    list_admins: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Page_AdminRow"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    create_admin: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CreateAdminBody"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CreatedAdmin"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    delete_admin: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Administrator ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Deleted */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    list_alerts: {
        parameters: {
            query?: {
                open?: boolean;
                acked?: boolean;
                cursor?: string;
                limit?: number;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Page_AlertRow"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    ack_alert: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Alert ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["AlertRow"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    audit: {
        parameters: {
            query?: {
                /** @description Inclusive, ms since the epoch. */
                from?: number;
                /** @description Exclusive, ms since the epoch. */
                to?: number;
                actor_kind?: string;
                actor_id?: string;
                target_kind?: string;
                target_id?: string;
                /** @description Exact action, or a prefix ending in `.` such as `vault.`. */
                action?: string;
                cursor?: string;
                limit?: number;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Page_AuditRow"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    login: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["LoginBody"];
            };
        };
        responses: {
            /** @description Logged in; sets the session cookie */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Me"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    logout: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Logged out; clears the session cookie */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    current: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Me"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    change_password: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["PasswordBody"];
            };
        };
        responses: {
            /** @description Changed; other sessions ended */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    reauth: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["ReauthBody"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Me"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    sessions: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SessionView"][];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    revoke_session: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Public session ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Ended */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    dismiss_backup_reminder: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Dismissed until one interval from now */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["BackupStatus"];
                };
            };
            /** @description `not_due`: the reminder is not due or is off */
            409: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    list_devices: {
        parameters: {
            query?: {
                user_id?: string;
                vault_id?: string;
                status?: components["schemas"]["StatusField"];
                online?: boolean;
                cursor?: string;
                limit?: number;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Page_DeviceView"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    create_device: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CreateDeviceBody"];
            };
        };
        responses: {
            /** @description Created; the connection info is shown only now */
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DeviceWithConnection"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    get_device: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Device ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DeviceView"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    delete_device: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Device ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Deleted */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    update_device: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Device ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateDeviceBody"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DeviceView"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    rotate_device_token: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Device ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description New token; the old one stops working */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["DeviceWithConnection"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    stream: {
        parameters: {
            query?: never;
            header?: {
                /** @description Resume after this event */
                "Last-Event-ID"?: string | null;
            };
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Server-sent events; see docs/05-admin-plane.md §5 */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "text/event-stream": string;
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    overview: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Overview"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    lockouts: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["LockoutView"][];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    clear_lockout: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Lockout key: `admin_login:<ip>`, `sync_ip:<ip>` or `sync_login:<login>@<ip>` */
                key: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Lifted */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    system: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SystemView"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    system_check: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Full reconciliation started */
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["SystemView"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    list_users: {
        parameters: {
            query?: {
                cursor?: string;
                limit?: number;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Page_UserSummary"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    create_user: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CreateUserBody"];
            };
        };
        responses: {
            201: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserSummary"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    get_user: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description User ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserSummary"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    delete_user: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description User ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Deleted */
            204: {
                headers: {
                    [name: string]: unknown;
                };
                content?: never;
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    update_user: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description User ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateUserBody"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["UserSummary"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    list_vaults: {
        parameters: {
            query?: {
                user_id?: string;
                cursor?: string;
                limit?: number;
            };
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["Page_VaultView"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    create_vault: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CreateVaultBody"];
            };
        };
        responses: {
            /** @description Created; provisioning */
            202: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["VaultView"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    get_vault: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Vault ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["VaultView"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    delete_vault: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Vault ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["DeleteVaultBody"];
            };
        };
        responses: {
            /** @description Deleting */
            202: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["VaultView"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    update_vault: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Vault ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["UpdateVaultBody"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["VaultView"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    compact_vault: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Vault ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Compacting */
            202: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["VaultView"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    reconcile_vault: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Vault ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            202: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["VaultView"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    reset_vault: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Vault ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Resetting */
            202: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["VaultView"];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    storage_accounts: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Vault ID */
                id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StorageAccountView"][];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
    rotate_storage_account: {
        parameters: {
            query?: never;
            header?: never;
            path: {
                /** @description Vault ID */
                id: string;
                /** @description Storage account ID */
                account_id: string;
            };
            cookie?: never;
        };
        requestBody?: never;
        responses: {
            /** @description Rotation underway */
            202: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["StorageAccountView"][];
                };
            };
            /** @description Error */
            default: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["ErrorBody"];
                };
            };
        };
    };
}
