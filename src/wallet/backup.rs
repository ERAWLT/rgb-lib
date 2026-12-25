use super::*;

const BACKUP_BUFFER_LEN_ENCRYPT: usize = 239; // 255 max, leaving 16 for the checksum
const BACKUP_BUFFER_LEN_DECRYPT: usize = BACKUP_BUFFER_LEN_ENCRYPT + 16;
const BACKUP_KEY_LENGTH: usize = 32;
const BACKUP_NONCE_LENGTH: usize = 19;
const BACKUP_VERSION: u8 = 1;

pub(crate) struct BackupPaths {
    encrypted: PathBuf,
    pub(crate) backup_pub_data: PathBuf,
    pub(crate) tempdir: TempDir,
    zip: PathBuf,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ScryptParams {
    log_n: u8,
    r: u32,
    p: u32,
    len: usize,
}

impl ScryptParams {
    pub(crate) fn new(log_n: Option<u8>, r: Option<u32>, p: Option<u32>) -> ScryptParams {
        ScryptParams {
            log_n: log_n.unwrap_or(Params::RECOMMENDED_LOG_N),
            r: r.unwrap_or(Params::RECOMMENDED_R),
            p: p.unwrap_or(Params::RECOMMENDED_P),
            len: BACKUP_KEY_LENGTH,
        }
    }
}

impl Default for ScryptParams {
    fn default() -> ScryptParams {
        ScryptParams::new(None, None, None)
    }
}

impl TryInto<Params> for ScryptParams {
    type Error = Error;

    fn try_into(self: ScryptParams) -> Result<Params, Error> {
        Params::new_with_output_len(self.log_n, self.r, self.p, self.len).map_err(|e| {
            Error::Internal {
                details: format!("invalid params {e}"),
            }
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct BackupPubData {
    scrypt_params: ScryptParams,
    salt: String,
    nonce: String,
    pub(crate) version: u8,
}

impl BackupPubData {
    fn nonce(&self) -> Result<[u8; BACKUP_NONCE_LENGTH], InternalError> {
        // ERA fork: a shorter nonce (a damaged or crafted backup file) is an error, not a panic
        self.nonce
            .as_bytes()
            .get(..BACKUP_NONCE_LENGTH)
            .and_then(|prefix| prefix.try_into().ok())
            .ok_or(InternalError::Unexpected)
    }
}

#[allow(async_fn_in_trait)]
pub trait WalletBackup: WalletCore {
    /// For now setting the scrypt params is done only for testing purposes,
    /// a few details should be refined before allowing to set this in the public API:
    /// - Which parameters should we allow users to change? Should we set sensible minimums?
    /// - Can we guarantee old backups can always be recovered in the future?
    fn backup_customize(
        &self,
        backup_path: &str,
        password: &str,
        scrypt_params: Option<ScryptParams>,
    ) -> Result<(), Error> {
        let txn = self.database().begin_transaction()?;
        let prev_backup_info = self.update_backup_info(&txn, true)?;
        txn.commit()?;
        match self.backup_raw(backup_path, password, scrypt_params) {
            Ok(()) => Ok(()),
            Err(e) => {
                error!(self.logger(), "Error during backup: {e:?}");
                let txn = self.database().begin_transaction()?;
                if let Some(prev_backup_info) = prev_backup_info {
                    let mut prev_backup_info: DbBackupInfoActMod = prev_backup_info.into();
                    // Model conversion marks fields unchanged; force the timestamp to be restored.
                    prev_backup_info.last_backup_timestamp.reset();
                    txn.update_backup_info(&mut prev_backup_info)?;
                } else {
                    txn.del_backup_info()?;
                }
                txn.commit()?;
                Err(e)
            }
        }
    }

    fn backup_raw(
        &self,
        backup_path: &str,
        password: &str,
        scrypt_params: Option<ScryptParams>,
    ) -> Result<(), Error> {
        // setup
        info!(self.logger(), "starting backup...");
        let backup_file = PathBuf::from(&backup_path);
        if backup_file.exists() {
            Err(Error::FileAlreadyExists {
                path: backup_path.to_string(),
            })?;
        }
        let tmp_base_path = get_parent_path(&backup_file)?;
        let files = get_backup_paths(&tmp_base_path)?;
        let scrypt_params = scrypt_params.unwrap_or_default();
        let salt: String = rand::rng()
            .sample_iter(&Alphanumeric)
            .take(24)
            .map(char::from)
            .collect();
        let str_params = serde_json::to_string(&scrypt_params).map_err(InternalError::from)?;
        debug!(
            self.logger(),
            "using generated scrypt params: {}", str_params
        );
        let nonce: String = rand::rng()
            .sample_iter(&Alphanumeric)
            .take(BACKUP_NONCE_LENGTH)
            .map(char::from)
            .collect();
        debug!(self.logger(), "using generated nonce: {}", &nonce);
        let backup_pub_data = BackupPubData {
            scrypt_params,
            salt,
            nonce,
            version: BACKUP_VERSION,
        };

        // create zip archive of wallet data
        debug!(
            self.logger(),
            "\nzipping {:?} to {:?}",
            &self.wallet_dir(),
            &files.zip
        );
        zip_dir(self.wallet_dir(), &files.zip, true, self.logger())?;

        // encrypt the backup file
        debug!(
            self.logger(),
            "\nencrypting {:?} to {:?}", &files.zip, &files.encrypted
        );
        encrypt_file(&files.zip, &files.encrypted, password, &backup_pub_data)?;

        // add backup nonce + salt + version to final zip file
        fs::write(
            files.backup_pub_data,
            serde_json::to_string(&backup_pub_data).unwrap(),
        )?;
        debug!(
            self.logger(),
            "\nzipping {:?} to {:?}", &files.tempdir, &backup_file
        );
        zip_dir(
            &PathBuf::from(files.tempdir.path()),
            &backup_file,
            false,
            self.logger(),
        )?;

        info!(self.logger(), "backup completed");
        Ok(())
    }

    /// Perform a VSS backup of the wallet
    ///
    /// Creates a backup of the wallet directory and uploads it to the VSS server.
    /// Returns the server-side version number of the uploaded backup.
    #[cfg(feature = "vss")]
    async fn vss_backup(&self, client: &super::vss::VssBackupClient) -> Result<i64, Error> {
        {
            let txn = self.database().begin_transaction()?;
            self.update_backup_info(&txn, true)?;
            txn.commit()?;
        }
        match self._vss_backup(client).await {
            Ok(version) => Ok(version),
            Err(e) => {
                // Reset: mark wallet as needing a backup again so backup_info() returns true.
                if let Ok(txn) = self.database().begin_transaction() {
                    let _ = self.update_backup_info(&txn, false);
                    let _ = txn.commit();
                }
                Err(e)
            }
        }
    }

    #[cfg(feature = "vss")]
    async fn _vss_backup(&self, client: &super::vss::VssBackupClient) -> Result<i64, Error> {
        info!(self.logger(), "Starting VSS backup...");
        let backup_data = super::vss::create_backup_data(self.wallet_dir(), self.logger())?;

        info!(self.logger(), "Uploading to VSS server...");
        let version = client.upload_backup(backup_data).await?;

        info!(self.logger(), "VSS backup completed, version: {}", version);
        Ok(version)
    }

    /// Configure VSS backup for this wallet, enabling automatic backups
    /// after state-changing operations.
    ///
    /// Once configured, the wallet will automatically upload backups to the
    /// VSS server after operations like send, receive, issue, etc.
    #[cfg(feature = "vss")]
    fn configure_vss_backup(&mut self, config: super::vss::VssBackupConfig) -> Result<(), Error> {
        let auto_backup = config.auto_backup;
        let client = super::vss::VssBackupClient::new(config)?;
        self.set_vss_client(Some(Arc::new(client)));
        info!(self.logger(), "VSS auto-backup configured");
        // Upload an initial backup if the wallet has unsaved state, so
        // enabling auto-backup never leaves an empty store behind.
        if auto_backup {
            let txn = self.database().begin_transaction()?;
            let backup_required = self.get_backup_info(&txn)?;
            txn.commit()?;
            if backup_required {
                info!(self.logger(), "VSS auto-backup: uploading initial backup");
                self.trigger_auto_backup();
            }
        }
        Ok(())
    }

    /// Disable VSS auto-backup.
    #[cfg(feature = "vss")]
    fn disable_vss_auto_backup(&mut self) {
        self.set_vss_client(None);
        info!(self.logger(), "VSS auto-backup disabled");
    }

    /// Trigger an automatic VSS backup if configured.
    ///
    /// This is called internally after state-changing operations. It creates
    /// the backup data synchronously, then spawns an async task for the upload.
    /// Errors are logged but not propagated (auto-backup is best-effort).
    /// If a backup is already in progress, the call is skipped.
    ///
    /// **Note:** The backup data (zip of the wallet directory) is created
    /// synchronously before the async upload task is spawned. This adds
    /// latency proportional to wallet directory size to the calling
    /// operation. The upload itself runs asynchronously and does not block.
    #[cfg(feature = "vss")]
    fn trigger_auto_backup(&self) {
        use std::sync::atomic::Ordering;

        /// Guard that resets the `AtomicBool` on drop, ensuring the flag is
        /// cleared even if the async task panics.
        struct BackupGuard(Arc<std::sync::atomic::AtomicBool>);
        impl Drop for BackupGuard {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }

        let Some(client) = self.vss_client() else {
            return;
        };

        if !client.auto_backup() {
            return;
        }

        // Skip if a backup is already in progress (swap returns the previous value;
        // if it was already true, another backup is running so we skip this one).
        if self.auto_backup_in_progress().swap(true, Ordering::SeqCst) {
            debug!(
                self.logger(),
                "VSS auto-backup: skipping, already in progress"
            );
            return;
        }

        let handle = client.handle().clone();

        // Create backup data synchronously (zip the wallet directory)
        let backup_data = match super::vss::create_backup_data(self.wallet_dir(), self.logger()) {
            Ok(data) => data,
            Err(e) => {
                error!(
                    self.logger(),
                    "VSS auto-backup: failed to create data: {}", e
                );
                client.record_auto_backup_result(Some(e.to_string()));
                self.auto_backup_in_progress()
                    .store(false, Ordering::SeqCst);
                return;
            }
        };

        // Clone what the spawned task needs
        let client = Arc::clone(client);
        let backup_mode = client.backup_mode();
        let logger = self.logger().clone();
        let database = Arc::clone(self.database_arc());
        let guard = BackupGuard(Arc::clone(self.auto_backup_in_progress()));

        let upload_future = async move {
            let _guard = guard;
            debug!(logger, "VSS auto-backup: uploading...");
            match client.upload_backup(backup_data).await {
                Ok(version) => {
                    info!(logger, "VSS auto-backup completed, version: {}", version);
                    client.record_auto_backup_result(None);
                    // Update backup timestamp on success
                    if let Ok(txn) = database.begin_transaction()
                        && let Ok(Some(backup_info)) = txn.get_backup_info()
                    {
                        let mut backup_info: DbBackupInfoActMod = backup_info.into();
                        backup_info.last_backup_timestamp = sea_orm::ActiveValue::Set(
                            time::OffsetDateTime::now_utc()
                                .unix_timestamp_nanos()
                                .to_string(),
                        );
                        if txn.update_backup_info(&mut backup_info).is_ok() {
                            let _ = txn.commit();
                        }
                    }
                }
                Err(e) => {
                    error!(logger, "VSS auto-backup failed: {}", e);
                    client.record_auto_backup_result(Some(e.to_string()));
                }
            }
        };

        match backup_mode {
            super::vss::VssBackupMode::Async => {
                handle.spawn(upload_future);
            }
            super::vss::VssBackupMode::Blocking => {
                // Use an OS thread so block_on() is safe even when called
                // from within a tokio worker thread.
                let _ = std::thread::spawn(move || handle.block_on(upload_future)).join();
            }
        }
    }

    /// Get VSS backup info
    ///
    /// Returns information about the current VSS backup state, including
    /// whether a backup exists on the server and if a new backup is needed.
    #[cfg(feature = "vss")]
    async fn vss_backup_info(
        &self,
        client: &super::vss::VssBackupClient,
    ) -> Result<super::vss::VssBackupInfo, Error> {
        let server_version = client.get_backup_version().await?;
        let backup_exists = server_version.is_some();
        let txn = self.database().begin_transaction()?;
        let backup_required = self.get_backup_info(&txn)?;
        txn.commit()?;

        Ok(super::vss::VssBackupInfo {
            backup_exists,
            server_version,
            backup_required,
            last_auto_backup_error: client.last_auto_backup_error(),
        })
    }

    /// No-op auto-backup trigger when VSS feature is not enabled.
    #[cfg(not(feature = "vss"))]
    fn trigger_auto_backup(&self) {}

    fn get_backup_info(&self, txn: &DbTxn) -> Result<bool, Error> {
        Ok(if let Some(backup_info) = txn.get_backup_info()? {
            backup_info
                .last_operation_timestamp
                .parse::<i128>()
                .unwrap()
                > backup_info.last_backup_timestamp.parse::<i128>().unwrap()
        } else {
            false
        })
    }

    fn update_backup_info_with_op_idx(
        &self,
        txn: &DbTxn,
        doing_backup: bool,
        last_processed_operation_idx: Option<i32>,
    ) -> Result<Option<DbBackupInfo>, Error> {
        let now = ActiveValue::Set(now().unix_timestamp_nanos().to_string());
        let last_processed_operation_idx = if last_processed_operation_idx.is_some() {
            ActiveValue::Set(last_processed_operation_idx)
        } else {
            ActiveValue::NotSet
        };
        Ok(if let Some(backup_info) = txn.get_backup_info()? {
            let prev_backup_info = backup_info.clone();
            let mut backup_info: DbBackupInfoActMod = backup_info.into();
            if doing_backup {
                backup_info.last_backup_timestamp = now;
            } else {
                backup_info.last_operation_timestamp = now;
            }
            backup_info.last_processed_operation_idx = last_processed_operation_idx;
            txn.update_backup_info(&mut backup_info)?;
            Some(prev_backup_info)
        } else {
            let (last_backup_timestamp, last_operation_timestamp) = if doing_backup {
                (now, ActiveValue::Set(s!("0")))
            } else {
                (ActiveValue::Set(s!("0")), now)
            };
            let backup_info = DbBackupInfoActMod {
                last_backup_timestamp,
                last_operation_timestamp,
                last_processed_operation_idx,
                ..Default::default()
            };
            txn.set_backup_info(backup_info)?;
            None
        })
    }

    fn update_backup_info(
        &self,
        txn: &DbTxn,
        doing_backup: bool,
    ) -> Result<Option<DbBackupInfo>, Error> {
        self.update_backup_info_with_op_idx(txn, doing_backup, None)
    }
}

/// Restore a backup from the given file and password to the provided target directory.
///
/// Failed extractions are discarded. If the restoring process exits before completion, restoring
/// again recovers the interrupted work. This does not guarantee durability after power loss.
///
/// Returns [`Error::WalletAlreadyOpen`] if another instance owns the destination wallet directory,
/// even if it already contains wallet data. An unlocked destination containing wallet data returns
/// [`Error::WalletDirAlreadyExists`].
/// Returns [`Error::FingerprintMismatch`] if an archived manifest names a different wallet.
pub fn restore_backup(backup_path: &str, password: &str, target_dir: &str) -> Result<(), Error> {
    // setup
    fs::create_dir_all(target_dir)?;
    let log_dir = Path::new(&target_dir);
    let log_name = format!("restore_{}", now().unix_timestamp());
    let (logger, _logger_guard) = setup_logger(log_dir, Some(&log_name))?;
    info!(logger, "starting restore...");
    let backup_file = PathBuf::from(backup_path);
    let tmp_base_path = get_parent_path(&backup_file)?;
    let files = get_backup_paths(&tmp_base_path)?;
    let target_dir_path = PathBuf::from(&target_dir);

    // unpack given zip file and retrieve backup data
    info!(logger, "unzipping {:?}", backup_file);
    unzip(&backup_file, &PathBuf::from(files.tempdir.path()), &logger)?;
    let json_pub_data = fs::read_to_string(files.backup_pub_data)?;
    debug!(logger, "using retrieved backup_pub_data: {}", json_pub_data);
    let backup_pub_data: BackupPubData =
        serde_json::from_str(json_pub_data.as_str()).map_err(InternalError::from)?;
    let version = backup_pub_data.version;
    debug!(logger, "retrieved version: {}", &version);
    if version != BACKUP_VERSION {
        return Err(Error::UnsupportedBackupVersion {
            version: version.to_string(),
        });
    }

    // decrypt backup
    info!(
        logger.clone(),
        "decrypting {:?} to {:?}", files.encrypted, files.zip
    );
    decrypt_file(&files.encrypted, &files.zip, password, &backup_pub_data)?;

    let fingerprint = get_fingerprint_from_zip(&files.zip)?;
    validate_restore_archive(&files.zip, &fingerprint)?;

    // restore files
    info!(
        logger.clone(),
        "unzipping {:?} to {:?}", &files.zip, &target_dir_path
    );
    with_restore_dir(target_dir, &fingerprint, |staging_dir| {
        unzip(&files.zip, staging_dir, &logger)
    })?;

    info!(logger, "restore completed");
    Ok(())
}

fn validate_restore_archive(zip_path: &PathBuf, fingerprint: &str) -> Result<(), Error> {
    #[derive(Deserialize)]
    struct ManifestFingerprint {
        master_fingerprint: String,
    }

    let invalid = || Error::InvalidFilePath {
        file_path: zip_path.to_string_lossy().into_owned(),
    };
    let root = Path::new(fingerprint);
    let mut components = root.components();
    if !matches!(components.next(), Some(std::path::Component::Normal(_)))
        || components.next().is_some()
    {
        return Err(invalid());
    }
    let mut archive = get_zip_archive(zip_path)?;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(InternalError::from)?;
        let path = entry.enclosed_name().ok_or_else(invalid)?;
        let Ok(relative) = path.strip_prefix(root) else {
            return Err(invalid());
        };
        if (relative.as_os_str().is_empty() && !entry.is_dir())
            || relative
                .components()
                .any(|c| c == std::path::Component::ParentDir)
            || relative.components().next().is_some_and(|c| {
                c.as_os_str().eq_ignore_ascii_case(WALLET_LOCK_FILE)
                    || c.as_os_str()
                        .eq_ignore_ascii_case(core::WALLET_RESTORE_MARKER)
            })
        {
            return Err(invalid());
        }
        // Older backups may have no manifest. If present, it must identify the directory we lock.
        if path.parent() == Some(root)
            && path
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case(core::WALLET_MANIFEST_FILE))
        {
            let manifest: ManifestFingerprint =
                serde_json::from_reader(entry).map_err(InternalError::from)?;
            if manifest.master_fingerprint != fingerprint {
                return Err(Error::FingerprintMismatch);
            }
        }
    }
    Ok(())
}

fn lock_empty_restore_dir(target_dir: &str, fingerprint: &str) -> Result<fs::File, Error> {
    let (wallet_dir, lock) = core::lock_wallet_dir_for_restore(target_dir, fingerprint, false)?;
    if wallet_dir.join(core::WALLET_RESTORE_MARKER).try_exists()? {
        cleanup_incomplete_restore(&wallet_dir)?;
    }
    // A constructor may have acquired and released the lock after we created the directory.
    for entry in fs::read_dir(&wallet_dir)? {
        if entry?.file_name() != WALLET_LOCK_FILE {
            return Err(Error::WalletDirAlreadyExists {
                path: wallet_dir.to_string_lossy().into_owned(),
            });
        }
    }
    Ok(lock)
}

// Called only under the directory lock, with a marker proving restore began in an empty wallet.
// Keep the marker until all payload files are gone, so failed cleanup still blocks constructors.
fn cleanup_incomplete_restore(wallet_dir: &Path) -> Result<(), Error> {
    for entry in fs::read_dir(wallet_dir)? {
        let entry = entry?;
        if entry.file_name() == WALLET_LOCK_FILE || entry.file_name() == core::WALLET_RESTORE_MARKER
        {
            continue;
        }
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    fs::remove_file(wallet_dir.join(core::WALLET_RESTORE_MARKER))?;
    Ok(())
}

fn with_restore_dir(
    target_dir: &str,
    fingerprint: &str,
    restore: impl FnOnce(&Path) -> Result<(), Error>,
) -> Result<(), Error> {
    let wallet_dir = Path::new(target_dir).join(fingerprint);
    create_dir_synced(&wallet_dir)?;
    // Reuse a directory holding nothing or only wallet.lock, after recovering an incomplete
    // restore if necessary. Never remove wallet.lock: another opener could lock a different inode.
    let _lock = lock_empty_restore_dir(target_dir, fingerprint)?;
    let marker = wallet_dir.join(core::WALLET_RESTORE_MARKER);
    fs::File::create_new(&marker)?;
    let result = (|| {
        // Stage inside the locked directory to guarantee the same filesystem, including when
        // the wallet directory is a symlink or mount point. The marker guards recovery if the
        // process exits during extraction or publication; it does not ensure power-loss durability.
        let staging_dir = tempfile::tempdir_in(&wallet_dir)?;
        restore(staging_dir.path())?;
        let staged_wallet = staging_dir.path().join(fingerprint);
        // Preserve the destination lockfile's inode by publishing entries, not the directory.
        for entry in fs::read_dir(&staged_wallet)? {
            let entry = entry?;
            let destination = wallet_dir.join(entry.file_name());
            fs::rename(entry.path(), &destination)?;
        }
        staging_dir.close()?;
        // persist the published names before clearing the incomplete-restore marker
        sync_dir(&wallet_dir)?;
        Ok(())
    })();
    if result.is_err() {
        // Preserve the restore error. If cleanup fails, the marker still blocks constructors and
        // allows a later restore to retry cleanup under the lock.
        let _ = cleanup_incomplete_restore(&wallet_dir);
    } else {
        fs::remove_file(marker)?;
        sync_dir(&wallet_dir)?;
    }
    result
}

pub(crate) fn get_backup_paths(tmp_base_path: &Path) -> Result<BackupPaths, Error> {
    fs::create_dir_all(tmp_base_path)?;
    let tempdir = tempfile::tempdir_in(tmp_base_path)?;
    let encrypted = tempdir.path().join("backup.enc");
    let backup_pub_data = tempdir.path().join("backup.pub_data");
    let zip = tempdir.path().join("backup.zip");
    Ok(BackupPaths {
        encrypted,
        backup_pub_data,
        tempdir,
        zip,
    })
}

fn get_parent_path(file: &Path) -> Result<PathBuf, Error> {
    if let Some(parent) = file.parent() {
        Ok(parent.to_path_buf())
    } else {
        Err(Error::IO {
            details: "provided file path has no parent".to_string(),
        })
    }
}

pub(crate) fn zip_dir(
    path_in: &PathBuf,
    path_out: &PathBuf,
    keep_last_path_component: bool,
    logger: &Logger,
) -> Result<(), Error> {
    // setup
    let writer = fs::File::create(path_out)?;
    let mut zip = ZipWriter::new(writer);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Zstd);
    let mut buffer = [0u8; 4096];

    // archive
    let prefix = if keep_last_path_component {
        if let Some(parent) = path_in.parent() {
            parent
        } else {
            return Err(Error::Internal {
                details: "no parent directory".to_string(),
            });
        }
    } else {
        path_in
    };
    // a legacy RGB store migration that crashed between retiring the legacy store and deleting it
    // can leave the retired copy behind: skip its whole subtree, the DB holds its data
    let entry_iterator = WalkDir::new(path_in)
        .into_iter()
        .filter_entry(|e| !e.path().ends_with(RGB_RUNTIME_DELETING_DIR));
    for entry in entry_iterator {
        let entry = entry.map_err(std::io::Error::from)?;
        let path = entry.path();
        let name = path.strip_prefix(prefix).map_err(InternalError::from)?;
        let name_str = name.to_str().ok_or_else(|| InternalError::Unexpected)?;
        if path.is_file() {
            if path.ends_with(LOG_FILE)
                || (path.parent() == Some(path_in.as_path())
                    && path.file_name().is_some_and(|n| {
                        n.eq_ignore_ascii_case(WALLET_LOCK_FILE)
                            || n.eq_ignore_ascii_case(core::WALLET_RESTORE_MARKER)
                    }))
            {
                continue;
            }; // skip runtime-only files
            debug!(logger, "adding file {path:?} as {name:?}");
            zip.start_file(name_str, options)
                .map_err(InternalError::from)?;
            let mut f = fs::File::open(path)?;
            loop {
                let read_count = f.read(&mut buffer)?;
                if read_count != 0 {
                    zip.write_all(&buffer[..read_count])?;
                } else {
                    break;
                }
            }
        } else if !name.as_os_str().is_empty() {
            debug!(logger, "adding directory {path:?} as {name:?}");
            zip.add_directory(name_str, options)
                .map_err(InternalError::from)?;
        }
    }

    // finalize
    let mut file = zip.finish().map_err(InternalError::from)?;
    file.flush()?;
    file.sync_all()?;

    Ok(())
}

fn get_zip_archive(zip_path: &PathBuf) -> Result<ZipArchive<fs::File>, Error> {
    let file = fs::File::open(zip_path).map_err(|_| Error::InvalidFilePath {
        file_path: zip_path.to_string_lossy().to_string(),
    })?;
    ZipArchive::new(file).map_err(|_| Error::InvalidFilePath {
        file_path: zip_path.to_string_lossy().to_string(),
    })
}

fn get_fingerprint_from_zip(zip_path: &PathBuf) -> Result<String, Error> {
    let archive = get_zip_archive(zip_path)?;
    let fingerprint = archive
        .name_for_index(0)
        .transpose()
        .map_err(InternalError::from)?
        .unwrap_or_default();
    Ok(fingerprint.to_string().replace("/", ""))
}

pub(crate) fn unzip(zip_path: &PathBuf, path_out: &Path, logger: &Logger) -> Result<(), Error> {
    let mut archive = get_zip_archive(zip_path)?;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(InternalError::from)?;
        let outpath = match file.enclosed_name() {
            Some(path) => path_out.join(path),
            None => continue,
        };
        if file.is_dir() {
            debug!(logger, "creating directory {i} as {}", outpath.display());
            fs::create_dir_all(&outpath)?;
        } else {
            debug!(
                logger,
                "extracting file {i} to {} ({} bytes)",
                outpath.display(),
                file.size()
            );
            if let Some(p) = outpath.parent()
                && !p.exists()
            {
                debug!(logger, "creating parent dir {}", p.display());
                fs::create_dir_all(p)?;
            }
            let mut outfile = fs::File::create(&outpath)?;
            io::copy(&mut file, &mut outfile)?;
        }
    }

    Ok(())
}

fn get_cypher_secrets(password: &str, backup_pub_data: &BackupPubData) -> Result<Key, Error> {
    // hash password using scrypt with the provided salt
    let password_bytes = password.as_bytes();
    let salt = Salt::from_b64(&backup_pub_data.salt).map_err(InternalError::from)?;
    let params = backup_pub_data.scrypt_params.clone().try_into()?;
    let mut hash = [0u8; BACKUP_KEY_LENGTH];
    scrypt(password_bytes, salt.as_ref(), &params, &mut hash).map_err(|_| Error::Internal {
        details: s!("failed to derive backup encryption key"),
    })?;

    // get key from password hash
    let key =
        Key::try_from(hash.as_slice()).expect("scrypt output length matches XChaCha20 key size");

    Ok(key)
}

pub(crate) fn stream_be32_nonce(
    prefix: &[u8; BACKUP_NONCE_LENGTH],
    position: u32,
    last_block: bool,
) -> XNonce {
    let mut nonce = [0u8; 24];
    nonce[..BACKUP_NONCE_LENGTH].copy_from_slice(prefix);
    nonce[BACKUP_NONCE_LENGTH..(BACKUP_NONCE_LENGTH + 4)].copy_from_slice(&position.to_be_bytes());
    nonce[BACKUP_NONCE_LENGTH + 4] = u8::from(last_block);
    nonce.into()
}

// A short chunk must mean EOF, not a short read, since it is authenticated as the last chunk.
fn read_backup_chunk(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

fn encrypt_file(
    path_cleartext: &PathBuf,
    path_encrypted: &PathBuf,
    password: &str,
    backup_pub_data: &BackupPubData,
) -> Result<(), Error> {
    let mut source = io::BufReader::new(fs::File::open(path_cleartext)?);
    let mut destination = io::BufWriter::new(fs::File::create(path_encrypted)?);
    encrypt_stream(&mut source, &mut destination, password, backup_pub_data)?;
    destination.flush()?;

    // remove the cleartext source only after all ciphertext has been written successfully
    fs::remove_file(path_cleartext)?;
    Ok(())
}

fn encrypt_stream(
    source: &mut impl Read,
    destination: &mut impl Write,
    password: &str,
    backup_pub_data: &BackupPubData,
) -> Result<(), Error> {
    let key = get_cypher_secrets(password, backup_pub_data)?;

    // - XChacha20Poly1305 is fast and requires no special hardware
    // - files are encrypted chunk-by-chunk to avoid buffering large backups in memory

    // setup
    let aead = XChaCha20Poly1305::new(&key);
    let nonce_prefix = backup_pub_data.nonce()?;
    let mut position: u32 = 0;
    let mut buffer = [0u8; BACKUP_BUFFER_LEN_ENCRYPT];

    // encrypt stream
    loop {
        let read_count = read_backup_chunk(source, &mut buffer)?;
        let is_last = read_count != BACKUP_BUFFER_LEN_ENCRYPT;
        if !is_last && position == u32::MAX {
            return Err(Error::Internal {
                details: s!("backup file too large"),
            });
        }

        let nonce = stream_be32_nonce(&nonce_prefix, position, is_last);
        let ciphertext = aead
            .encrypt(&nonce, &buffer[..read_count])
            .expect("chunk size is within XChaCha20Poly1305 limits");
        destination.write_all(&ciphertext)?;

        if is_last {
            break;
        }
        position += 1;
    }

    Ok(())
}

fn decrypt_file(
    path_encrypted: &PathBuf,
    path_cleartext: &PathBuf,
    password: &str,
    backup_pub_data: &BackupPubData,
) -> Result<(), Error> {
    let mut source = io::BufReader::new(fs::File::open(path_encrypted)?);
    let mut destination = io::BufWriter::new(fs::File::create(path_cleartext)?);
    decrypt_stream(&mut source, &mut destination, password, backup_pub_data)?;
    destination.flush()?;
    Ok(())
}

fn decrypt_stream(
    source: &mut impl Read,
    destination: &mut impl Write,
    password: &str,
    backup_pub_data: &BackupPubData,
) -> Result<(), Error> {
    let key = get_cypher_secrets(password, backup_pub_data)?;

    // setup
    let aead = XChaCha20Poly1305::new(&key);
    let nonce_prefix = backup_pub_data.nonce()?;
    let mut position: u32 = 0;
    let mut buffer = [0u8; BACKUP_BUFFER_LEN_DECRYPT];

    // decrypt stream
    loop {
        let read_count = read_backup_chunk(source, &mut buffer)?;
        if read_count == BACKUP_BUFFER_LEN_DECRYPT {
            if position == u32::MAX {
                return Err(Error::Internal {
                    details: s!("backup file too large"),
                });
            }
            let nonce = stream_be32_nonce(&nonce_prefix, position, false);
            let cleartext = aead
                .decrypt(&nonce, buffer.as_slice())
                .map_err(|_| Error::WrongPassword)?;
            destination.write_all(&cleartext)?;
        } else if read_count == 0 {
            // ERA fork: the file ends without its final block, the only short one, which
            // encrypt_file always writes (a tag alone for data that fills its last block). Every
            // block so far authenticated, so the password is right and the file is cut short:
            // what came out is a prefix of the backup, not the backup.
            return Err(Error::IO {
                details: s!("the encrypted backup ends without its final block: it is truncated"),
            });
        } else {
            let nonce = stream_be32_nonce(&nonce_prefix, position, true);
            let cleartext = aead
                .decrypt(&nonce, &buffer[..read_count])
                .map_err(|_| Error::WrongPassword)?;
            destination.write_all(&cleartext)?;
            break;
        }
        position += 1;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::generate_keys;
    use crate::wallet::test::PrivateDataDir;

    fn test_pub_data() -> BackupPubData {
        BackupPubData {
            scrypt_params: ScryptParams::new(Some(1), Some(1), Some(1)),
            salt: "abcdefghijklmnopqrstuvwx".to_string(),
            nonce: "abcdefghijklmnopqrs".to_string(),
            version: BACKUP_VERSION,
        }
    }

    fn package_backup(archive_path: &PathBuf, backup_path: &PathBuf) {
        let files = get_backup_paths(backup_path.parent().unwrap()).unwrap();
        let pub_data = test_pub_data();
        encrypt_file(archive_path, &files.encrypted, "password", &pub_data).unwrap();
        fs::write(
            &files.backup_pub_data,
            serde_json::to_vec(&pub_data).unwrap(),
        )
        .unwrap();
        let logger = Logger::root(slog::Discard, slog::o!());
        zip_dir(
            &files.tempdir.path().to_path_buf(),
            backup_path,
            false,
            &logger,
        )
        .unwrap();
    }

    #[test]
    fn restore_excludes_wallet_creation_and_another_restore() {
        let data_dir = PrivateDataDir::new();
        let keys = generate_keys(BitcoinNetwork::Regtest, WitnessVersion::Taproot);
        let wallet_keys = SinglesigKeys::from_keys(&keys, None);
        let marker = data_dir.sub_path(&keys.master_fingerprint).join("restored");
        with_restore_dir(
            &data_dir.string(),
            &keys.master_fingerprint,
            |staging_dir| {
                let staged_wallet = staging_dir.join(&keys.master_fingerprint);
                fs::create_dir(&staged_wallet)?;
                fs::write(staged_wallet.join("restored"), b"restored state")?;
                std::thread::scope(|scope| {
                    let open =
                        scope.spawn(|| Wallet::new(data_dir.wallet_data(), wallet_keys.clone()));
                    let restore = scope.spawn(|| {
                        with_restore_dir(&data_dir.string(), &keys.master_fingerprint, |_| {
                            panic!("a second restore must not extract files")
                        })
                    });
                    let error = open.join().unwrap().err().unwrap();
                    assert_matches!(error, Error::WalletAlreadyOpen { .. });
                    let result: Result<(), Error> = restore.join().unwrap();
                    assert_matches!(result, Err(Error::WalletAlreadyOpen { .. }));
                });
                assert!(!marker.exists());
                Ok(())
            },
        )
        .unwrap();
        let _wallet = Wallet::new(data_dir.wallet_data(), wallet_keys).unwrap();
        assert_eq!(fs::read(marker).unwrap(), b"restored state");
    }

    #[test]
    fn restore_reuses_empty_or_lock_only_directory() {
        for existing_lock in [false, true] {
            let data_dir = PrivateDataDir::new();
            let fingerprint = "abcd1234";
            let wallet_dir = data_dir.sub_path(fingerprint);
            fs::create_dir(&wallet_dir).unwrap();
            let lock_path = wallet_dir.join(WALLET_LOCK_FILE);
            if existing_lock {
                fs::write(&lock_path, b"persistent lockfile").unwrap();
            }
            with_restore_dir(&data_dir.string(), fingerprint, |staging_dir| {
                let staged_wallet = staging_dir.join(fingerprint);
                fs::create_dir(&staged_wallet)?;
                fs::write(staged_wallet.join("restored"), b"restored state")?;
                Ok(())
            })
            .unwrap();
            assert_eq!(
                fs::read(wallet_dir.join("restored")).unwrap(),
                b"restored state"
            );
            if existing_lock {
                assert_eq!(fs::read(lock_path).unwrap(), b"persistent lockfile");
            }
        }
    }

    #[test]
    fn constructor_wins_between_restore_directory_creation_and_lock() {
        let data_dir = PrivateDataDir::new();
        let keys = generate_keys(BitcoinNetwork::Regtest, WitnessVersion::Taproot);
        let wallet_dir = data_dir.sub_path(&keys.master_fingerprint);
        fs::create_dir(&wallet_dir).unwrap();
        let wallet = Wallet::new(
            data_dir.wallet_data(),
            SinglesigKeys::from_keys(&keys, None),
        )
        .unwrap();
        let manifest = fs::read(wallet_dir.join(core::WALLET_MANIFEST_FILE)).unwrap();
        let result = lock_empty_restore_dir(&data_dir.string(), &keys.master_fingerprint);
        assert_matches!(result, Err(Error::WalletAlreadyOpen { .. }));
        drop(wallet);
        let result = with_restore_dir(&data_dir.string(), &keys.master_fingerprint, |_| {
            panic!("an existing wallet must not be overwritten")
        });
        assert_matches!(result, Err(Error::WalletDirAlreadyExists { .. }));
        assert_eq!(
            fs::read(wallet_dir.join(core::WALLET_MANIFEST_FILE)).unwrap(),
            manifest
        );
    }

    #[test]
    fn failed_restore_discards_partial_files_and_allows_retry() {
        let data_dir = PrivateDataDir::new();
        let fingerprint = "abcd1234";
        let marker = data_dir.sub_path(fingerprint).join("partial");
        let result = with_restore_dir(&data_dir.string(), fingerprint, |staging_dir| {
            let staged_wallet = staging_dir.join(fingerprint);
            fs::create_dir(&staged_wallet)?;
            fs::write(staged_wallet.join("partial"), b"partial restore")?;
            Err(Error::Internal {
                details: s!("restore failed"),
            })
        });
        assert_matches!(result, Err(Error::Internal { .. }));
        assert!(!marker.exists());
        assert_eq!(fs::read_dir(data_dir.path()).unwrap().count(), 1);
        let (wallet_dir, lock) = lock_wallet_dir(&data_dir.string(), fingerprint, false).unwrap();
        assert_eq!(fs::read_dir(wallet_dir).unwrap().count(), 1);
        drop(lock);
        with_restore_dir(&data_dir.string(), fingerprint, |staging_dir| {
            let staged_wallet = staging_dir.join(fingerprint);
            fs::create_dir(&staged_wallet)?;
            fs::write(staged_wallet.join("restored"), b"complete restore")?;
            Ok(())
        })
        .unwrap();
        assert_eq!(
            fs::read(data_dir.sub_path(fingerprint).join("restored")).unwrap(),
            b"complete restore"
        );
    }

    #[test]
    fn failed_cleanup_preserves_restore_error_and_blocks_opening() {
        let data_dir = PrivateDataDir::new();
        let fingerprint = "abcd1234";
        let wallet_dir = data_dir.sub_path(fingerprint);
        let marker = wallet_dir.join(core::WALLET_RESTORE_MARKER);
        let result = with_restore_dir(&data_dir.string(), fingerprint, |_| {
            // Inject a cleanup error without relying on platform permissions or file sharing.
            // remove_file cannot remove a directory, so cleanup cannot remove this marker.
            fs::remove_file(&marker)?;
            fs::create_dir(&marker)?;
            Err(Error::Internal {
                details: s!("original restore failure"),
            })
        });
        assert_matches!(result, Err(Error::Internal { details }) if details == "original restore failure");
        assert!(marker.exists());
        let error = Wallet::load(&data_dir.string(), fingerprint, None)
            .err()
            .unwrap();
        assert_matches!(error, Error::WalletRestoreIncomplete { .. });

        // Remove the injected obstruction; the next restore can recover using the marker.
        fs::remove_dir(&marker).unwrap();
        fs::write(&marker, b"").unwrap();
        with_restore_dir(&data_dir.string(), fingerprint, |staging_dir| {
            fs::create_dir(staging_dir.join(fingerprint))?;
            Ok(())
        })
        .unwrap();
        assert!(!marker.exists());
        assert_eq!(fs::read_dir(&wallet_dir).unwrap().count(), 1);
    }

    #[test]
    fn failed_restore_lock_allows_retry() {
        let data_dir = PrivateDataDir::new();
        let fingerprint = "abcd1234";
        let lock_path = data_dir.sub_path(fingerprint).join(WALLET_LOCK_FILE);
        fs::create_dir_all(&lock_path).unwrap();
        let result = with_restore_dir(&data_dir.string(), fingerprint, |_| {
            panic!("failed locking must not extract files")
        });
        assert_matches!(result, Err(Error::IO { .. }));
        // Repair the invalid lockfile, leaving the directory created by the failed attempt.
        fs::remove_dir(&lock_path).unwrap();
        with_restore_dir(&data_dir.string(), fingerprint, |staging_dir| {
            fs::create_dir(staging_dir.join(fingerprint))?;
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn interrupted_publication_blocks_constructors_and_allows_retry() {
        let data_dir = PrivateDataDir::new();
        let keys = generate_keys(BitcoinNetwork::Regtest, WitnessVersion::Taproot);
        let wallet_keys = SinglesigKeys::from_keys(&keys, None);
        let wallet_dir = data_dir.sub_path(&keys.master_fingerprint);
        fs::create_dir_all(wallet_dir.join("partial/nested")).unwrap();
        // Simulate process exit after moving only part of the staged wallet into place.
        fs::write(wallet_dir.join(core::WALLET_RESTORE_MARKER), b"").unwrap();
        fs::write(wallet_dir.join(WALLET_LOCK_FILE), b"persistent lockfile").unwrap();
        let manifest_path = wallet_dir.join(core::WALLET_MANIFEST_FILE);
        fs::write(&manifest_path, b"must not be read").unwrap();
        let error = Wallet::new(data_dir.wallet_data(), wallet_keys.clone())
            .err()
            .unwrap();
        assert_matches!(error, Error::WalletRestoreIncomplete { .. });
        let error = Wallet::load(&data_dir.string(), &keys.master_fingerprint, None)
            .err()
            .unwrap();
        assert_matches!(error, Error::WalletRestoreIncomplete { .. });
        assert_eq!(fs::read(&manifest_path).unwrap(), b"must not be read");

        with_restore_dir(
            &data_dir.string(),
            &keys.master_fingerprint,
            |staging_dir| {
                assert!(!manifest_path.exists());
                assert!(!wallet_dir.join("partial").exists());
                let staged_wallet = staging_dir.join(&keys.master_fingerprint);
                fs::create_dir(&staged_wallet)?;
                fs::write(staged_wallet.join("restored"), b"complete restore")?;
                Ok(())
            },
        )
        .unwrap();
        assert!(!wallet_dir.join(core::WALLET_RESTORE_MARKER).exists());
        assert_eq!(
            fs::read(wallet_dir.join(WALLET_LOCK_FILE)).unwrap(),
            b"persistent lockfile"
        );
        let _wallet = Wallet::new(data_dir.wallet_data(), wallet_keys).unwrap();
        assert_eq!(
            fs::read(wallet_dir.join("restored")).unwrap(),
            b"complete restore"
        );
    }

    #[test]
    fn failed_publication_cleans_destination_and_allows_retry() {
        let data_dir = PrivateDataDir::new();
        let fingerprint = "abcd1234";
        let wallet_dir = data_dir.sub_path(fingerprint);
        let result = with_restore_dir(&data_dir.string(), fingerprint, |staging_dir| {
            let staged_wallet = staging_dir.join(fingerprint);
            fs::create_dir(&staged_wallet)?;
            fs::write(staged_wallet.join("payload"), b"restored data")?;
            fs::create_dir(staged_wallet.join("conflict"))?;
            // Inject an I/O failure: rename cannot replace a nonempty directory.
            fs::create_dir(wallet_dir.join("conflict"))?;
            fs::write(wallet_dir.join("conflict/child"), b"rename must fail")?;
            Ok(())
        });
        assert_matches!(result, Err(Error::IO { .. }));
        assert_eq!(fs::read_dir(&wallet_dir).unwrap().count(), 1);
        assert!(wallet_dir.join(WALLET_LOCK_FILE).exists());
        with_restore_dir(&data_dir.string(), fingerprint, |staging_dir| {
            fs::create_dir(staging_dir.join(fingerprint))?;
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn failed_unzip_does_not_publish_a_partial_wallet() {
        let data_dir = PrivateDataDir::new();
        let wallet = data_dir.wallet(true, None);
        let fingerprint = wallet.get_keys().master_fingerprint;
        let manifest = fs::read(wallet.get_wallet_dir().join(core::WALLET_MANIFEST_FILE)).unwrap();
        let archive_path = data_dir.sub_path("backup.zip");
        let backup_path = data_dir.sub_path("backup.rgb-lib_backup");
        let target_dir = data_dir.sub_path("restore");

        for fail in [true, false] {
            let mut archive = ZipWriter::new(fs::File::create(&archive_path).unwrap());
            archive
                .add_directory(format!("{fingerprint}/"), SimpleFileOptions::default())
                .unwrap();
            archive
                .start_file(
                    format!("{fingerprint}/{}", core::WALLET_MANIFEST_FILE),
                    SimpleFileOptions::default(),
                )
                .unwrap();
            archive.write_all(&manifest).unwrap();
            archive
                .start_file(
                    format!("{fingerprint}/payload"),
                    SimpleFileOptions::default(),
                )
                .unwrap();
            archive.write_all(b"restored data").unwrap();
            if fail {
                // This passes archive validation but fails extraction after writing the manifest.
                archive
                    .start_file(
                        format!("{fingerprint}/payload/child"),
                        SimpleFileOptions::default(),
                    )
                    .unwrap();
                archive
                    .write_all(b"cannot create a child of a file")
                    .unwrap();
            }
            archive.finish().unwrap();
            package_backup(&archive_path, &backup_path);
            let result = restore_backup(
                backup_path.to_str().unwrap(),
                "password",
                target_dir.to_str().unwrap(),
            );
            let wallet_dir = target_dir.join(&fingerprint);
            if fail {
                assert_matches!(result, Err(Error::IO { .. }));
                assert_eq!(fs::read_dir(&wallet_dir).unwrap().count(), 1);
                assert!(wallet_dir.join(WALLET_LOCK_FILE).exists());
                let error = Wallet::load(target_dir.to_str().unwrap(), &fingerprint, None)
                    .err()
                    .unwrap();
                assert_matches!(error, Error::InexistentWalletManifest { .. });
            } else {
                result.unwrap();
                assert_eq!(
                    fs::read(wallet_dir.join(core::WALLET_MANIFEST_FILE)).unwrap(),
                    manifest
                );
                assert_eq!(
                    fs::read(wallet_dir.join("payload")).unwrap(),
                    b"restored data"
                );
            }
            // Apart from restore logs, only the destination wallet remains.
            assert!(fs::read_dir(&target_dir).unwrap().all(|entry| {
                let entry = entry.unwrap();
                !entry.file_type().unwrap().is_dir() || entry.file_name() == fingerprint.as_str()
            }));
        }
    }

    #[test]
    fn restore_archive_must_stay_inside_the_locked_wallet() {
        let dir = tempfile::tempdir().unwrap();
        let archive_path = dir.path().join("backup.zip");
        for name in [
            "other/file",
            "abcd1234x/file",
            "abcd1234",
            "abcd1234/../other/file",
            "abcd1234/wallet.lock",
            "abcd1234/wallet.lock/child",
            "abcd1234/WALLET.LOCK",
            "abcd1234/Wallet.Lock/child",
            "abcd1234/restore.in_progress",
            "abcd1234/RESTORE.IN_PROGRESS/child",
        ] {
            let mut archive = ZipWriter::new(fs::File::create(&archive_path).unwrap());
            archive
                .add_directory("abcd1234/", SimpleFileOptions::default())
                .unwrap();
            archive
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(b"must not be restored").unwrap();
            archive.finish().unwrap();
            let result = validate_restore_archive(&archive_path, "abcd1234");
            assert_matches!(result, Err(Error::InvalidFilePath { .. }));
        }
    }

    #[test]
    fn restore_archive_only_requires_manifest_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        let archive_path = dir.path().join("backup.zip");
        for fingerprint in ["abcd1234", "different"] {
            let mut archive = ZipWriter::new(fs::File::create(&archive_path).unwrap());
            archive
                .add_directory("abcd1234/", SimpleFileOptions::default())
                .unwrap();
            archive
                .start_file(
                    "abcd1234/wallet_manifest.json",
                    SimpleFileOptions::default(),
                )
                .unwrap();
            // A future manifest can rename settings without changing its wallet identity.
            serde_json::to_writer(
                &mut archive,
                &serde_json::json!({
                    "version": u8::MAX,
                    "master_fingerprint": fingerprint,
                    "future_setting": true,
                }),
            )
            .unwrap();
            archive.finish().unwrap();

            let result = validate_restore_archive(&archive_path, "abcd1234");
            if fingerprint == "abcd1234" {
                result.unwrap();
            } else {
                assert_matches!(result, Err(Error::FingerprintMismatch));
            }
        }
    }

    #[test]
    fn restore_checks_manifest_before_extracting() {
        let data_dir = PrivateDataDir::new();
        let keys = generate_keys(BitcoinNetwork::Regtest, WitnessVersion::Taproot);
        let mut manifest = core::WalletManifest::new(
            &data_dir.wallet_data(),
            &SinglesigKeys::from_keys(&keys, None),
        );
        let archive_path = data_dir.sub_path("backup.zip");
        for fingerprint in [&keys.master_fingerprint, "different"] {
            manifest.master_fingerprint = fingerprint.to_string();
            let mut archive = ZipWriter::new(fs::File::create(&archive_path).unwrap());
            archive
                .add_directory(
                    format!("{}/", keys.master_fingerprint),
                    SimpleFileOptions::default(),
                )
                .unwrap();
            archive
                .start_file(
                    format!("{}/{}", keys.master_fingerprint, core::WALLET_MANIFEST_FILE),
                    SimpleFileOptions::default(),
                )
                .unwrap();
            serde_json::to_writer(&mut archive, &manifest).unwrap();
            archive.finish().unwrap();

            let result = validate_restore_archive(&archive_path, &keys.master_fingerprint);
            if fingerprint == keys.master_fingerprint {
                result.unwrap();
            } else {
                assert_matches!(result, Err(Error::FingerprintMismatch));
            }
        }

        // Package the mismatched archive as a real backup and check the public restore path.
        let backup_path = data_dir.sub_path("backup.rgb-lib_backup");
        package_backup(&archive_path, &backup_path);
        let target_dir = data_dir.sub_path("restore");
        let result = restore_backup(
            backup_path.to_str().unwrap(),
            "password",
            target_dir.to_str().unwrap(),
        );
        assert_matches!(result, Err(Error::FingerprintMismatch));
        assert!(!target_dir.join(&keys.master_fingerprint).exists());
    }

    #[test]
    fn zip_dir_missing_source() {
        let tempdir = tempfile::tempdir().unwrap();
        let source = tempdir.path().join("missing");
        let archive = tempdir.path().join("backup.zip");
        let logger = slog::Logger::root(slog::Discard, slog::o!());
        let result = zip_dir(&source, &archive, false, &logger);
        assert!(matches!(result, Err(Error::IO { details }) if details.contains("missing")));
    }

    #[cfg(unix)]
    #[test]
    fn zip_dir_unreadable_directory() {
        let tempdir = tempfile::tempdir().unwrap();
        let source = tempdir.path().join("source");
        let unreadable = source.join("unreadable");
        fs::create_dir_all(&unreadable).unwrap();
        fs::write(unreadable.join("contents"), b"must not be silently omitted").unwrap();
        let permissions = fs::metadata(&unreadable).unwrap().permissions();
        let _guard = RestorePermissions(&unreadable, permissions);
        fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();

        // Permission bits are not enforced for privileged users (root or CAP_DAC_OVERRIDE).
        if fs::read_dir(&unreadable).is_ok() {
            return;
        }

        let logger = slog::Logger::root(slog::Discard, slog::o!());
        let result = zip_dir(&source, &tempdir.path().join("backup.zip"), false, &logger);
        assert!(matches!(result, Err(Error::IO { details }) if details.contains("unreadable")));
    }

    #[test]
    fn zip_zstd_round_trip() {
        let tempdir = tempfile::tempdir().unwrap();
        let source = tempdir.path().join("wallet-fingerprint");
        fs::create_dir_all(source.join("nested/empty")).unwrap();
        // larger than the zip_dir copy buffer, so it gets written in multiple chunks
        let payload: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
        fs::write(source.join("nested/payload"), &payload).unwrap();
        fs::write(source.join(LOG_FILE), b"must not be archived").unwrap();
        fs::write(source.join(WALLET_LOCK_FILE), b"runtime ownership only").unwrap();
        fs::write(source.join("WALLET.LOCK"), b"runtime ownership only").unwrap();
        fs::write(
            source.join(core::WALLET_RESTORE_MARKER),
            b"runtime state only",
        )
        .unwrap();
        fs::write(source.join("RESTORE.IN_PROGRESS"), b"runtime state only").unwrap();
        let archive_path = tempdir.path().join("backup.zip");
        let logger = slog::Logger::root(slog::Discard, slog::o!());

        zip_dir(&source, &archive_path, true, &logger).unwrap();
        // Legacy backups without a manifest can still be restored.
        validate_restore_archive(&archive_path, "wallet-fingerprint").unwrap();

        // archive contains the wallet dir (empty dirs included), without the log file
        {
            let mut archive = ZipArchive::new(fs::File::open(&archive_path).unwrap()).unwrap();
            let mut names = archive
                .file_names()
                .map(|n| n.unwrap().into_owned())
                .collect::<Vec<_>>();
            names.sort();
            assert_eq!(
                names,
                [
                    "wallet-fingerprint/",
                    "wallet-fingerprint/nested/",
                    "wallet-fingerprint/nested/empty/",
                    "wallet-fingerprint/nested/payload",
                ]
            );
            let entry = archive
                .by_name("wallet-fingerprint/nested/payload")
                .unwrap();
            assert_eq!(entry.compression(), zip::CompressionMethod::Zstd);
        }
        assert_eq!(
            get_fingerprint_from_zip(&archive_path).unwrap(),
            "wallet-fingerprint"
        );

        let output = tempdir.path().join("restored");
        unzip(&archive_path, &output, &logger).unwrap();
        assert_eq!(
            fs::read(output.join("wallet-fingerprint/nested/payload")).unwrap(),
            payload
        );
        assert!(output.join("wallet-fingerprint/nested/empty").is_dir());
        assert!(!output.join("wallet-fingerprint").join(LOG_FILE).exists());
        assert!(
            !output
                .join("wallet-fingerprint")
                .join(WALLET_LOCK_FILE)
                .exists()
        );
    }

    #[test]
    fn unzip_stays_inside_output_dir() {
        let tempdir = tempfile::tempdir().unwrap();
        let archive_path = tempdir.path().join("malicious.zip");
        let mut zip = ZipWriter::new(fs::File::create(&archive_path).unwrap());
        for name in [
            "../escaped",
            "safe/../../escaped_nested",
            "/absolute",
            "safe/file",
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(name.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let logger = slog::Logger::root(slog::Discard, slog::o!());

        let output = tempdir.path().join("restored");
        unzip(&archive_path, &output, &logger).unwrap();

        // entries escaping the output dir are skipped
        assert!(!tempdir.path().join("escaped").exists());
        assert!(!tempdir.path().join("escaped_nested").exists());
        // absolute paths are made relative to the output dir
        assert_eq!(fs::read(output.join("absolute")).unwrap(), b"/absolute");
        assert_eq!(fs::read(output.join("safe/file")).unwrap(), b"safe/file");
    }

    #[cfg(unix)]
    #[test]
    fn restore_publication_sync_failure_leaves_recoverable_marker() {
        let data_dir = PrivateDataDir::new();
        let fingerprint = "abcd1234";
        let wallet_dir = data_dir.sub_path(fingerprint);
        fs::create_dir(&wallet_dir).unwrap();
        let permissions = fs::metadata(&wallet_dir).unwrap().permissions();
        let guard = RestorePermissions(&wallet_dir, permissions.clone());
        let restricted_permissions = fs::Permissions::from_mode(0o311);
        fs::set_permissions(&wallet_dir, restricted_permissions.clone()).unwrap();
        // privileged users can still read directories without read permission
        if fs::File::open(&wallet_dir).is_ok() {
            return;
        }
        fs::set_permissions(&wallet_dir, permissions).unwrap();

        let result = with_restore_dir(&data_dir.string(), fingerprint, |staging_dir| {
            let staged_wallet = staging_dir.join(fingerprint);
            fs::create_dir(&staged_wallet)?;
            fs::write(staged_wallet.join("published"), b"restore payload")?;
            // allow publication, but prevent opening the wallet directory for its final sync
            fs::set_permissions(&wallet_dir, restricted_permissions)?;
            Ok(())
        });
        assert_matches!(result, Err(Error::IO { .. }));
        assert_eq!(
            fs::read(wallet_dir.join("published")).unwrap(),
            b"restore payload"
        );
        assert!(wallet_dir.join(core::WALLET_RESTORE_MARKER).is_file());

        drop(guard);
        with_restore_dir(&data_dir.string(), fingerprint, |staging_dir| {
            let staged_wallet = staging_dir.join(fingerprint);
            fs::create_dir(&staged_wallet)?;
            fs::write(staged_wallet.join("retried"), b"complete restore")?;
            Ok(())
        })
        .unwrap();
        assert!(!wallet_dir.join("published").exists());
        assert_eq!(
            fs::read(wallet_dir.join("retried")).unwrap(),
            b"complete restore"
        );
        assert!(!wallet_dir.join(core::WALLET_RESTORE_MARKER).exists());
    }

    struct ShortReads<'a> {
        data: &'a [u8],
        interrupted: bool,
    }

    impl Read for ShortReads<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.interrupted = !self.interrupted;
            if self.interrupted {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let len = buffer.len().min(7);
            self.data.read(&mut buffer[..len])
        }
    }

    #[test]
    fn backup_chunk_handles_short_and_interrupted_reads() {
        for chunk_len in [BACKUP_BUFFER_LEN_ENCRYPT, BACKUP_BUFFER_LEN_DECRYPT] {
            for len in [0, 1, chunk_len - 1, chunk_len, chunk_len + 1, 2 * chunk_len] {
                let data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
                let mut reader = ShortReads {
                    data: &data,
                    interrupted: false,
                };
                let mut buffer = vec![0u8; chunk_len];
                for chunk in data.chunks_exact(chunk_len) {
                    assert_eq!(
                        read_backup_chunk(&mut reader, &mut buffer).unwrap(),
                        chunk_len
                    );
                    assert_eq!(buffer, chunk);
                }
                let remainder = data.chunks_exact(chunk_len).remainder();
                assert_eq!(
                    read_backup_chunk(&mut reader, &mut buffer).unwrap(),
                    remainder.len()
                );
                assert_eq!(&buffer[..remainder.len()], remainder);
                assert_eq!(read_backup_chunk(&mut reader, &mut buffer).unwrap(), 0);
            }
        }
    }

    #[test]
    fn backup_chunk_propagates_read_errors() {
        struct FailingReader;

        impl Read for FailingReader {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("read failed"))
            }
        }

        let mut reader = b"partial chunk".as_slice().chain(FailingReader);
        let mut buffer = [0u8; BACKUP_BUFFER_LEN_ENCRYPT];
        let error = read_backup_chunk(&mut reader, &mut buffer).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Other);
        assert_eq!(error.to_string(), "read failed");
    }

    #[test]
    fn backup_encryption_roundtrip_at_chunk_boundaries() {
        let dir = tempfile::tempdir().unwrap();
        let cleartext_path = dir.path().join("backup.zip");
        let encrypted_path = dir.path().join("backup.enc");
        let pub_data = test_pub_data();
        for len in [
            0,
            1,
            BACKUP_BUFFER_LEN_ENCRYPT - 1,
            BACKUP_BUFFER_LEN_ENCRYPT,
            BACKUP_BUFFER_LEN_ENCRYPT + 1,
            2 * BACKUP_BUFFER_LEN_ENCRYPT,
            2 * BACKUP_BUFFER_LEN_ENCRYPT + 1,
            10_000,
        ] {
            let data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            let mut source = ShortReads {
                data: &data,
                interrupted: false,
            };
            let mut encrypted = Vec::new();
            encrypt_stream(&mut source, &mut encrypted, "password", &pub_data).unwrap();
            // Full chunks are followed by a final chunk, even when the latter is empty.
            let chunk_count = len / BACKUP_BUFFER_LEN_ENCRYPT + 1;
            assert_eq!(encrypted.len(), len + chunk_count * 16);
            let mut source = ShortReads {
                data: &encrypted,
                interrupted: false,
            };
            let mut decrypted = Vec::new();
            decrypt_stream(&mut source, &mut decrypted, "password", &pub_data).unwrap();
            assert_eq!(decrypted, data);

            fs::write(&cleartext_path, &data).unwrap();
            encrypt_file(&cleartext_path, &encrypted_path, "password", &pub_data).unwrap();
            assert!(!cleartext_path.exists());
            assert_eq!(fs::read(&encrypted_path).unwrap(), encrypted);
            decrypt_file(&encrypted_path, &cleartext_path, "password", &pub_data).unwrap();
            assert_eq!(fs::read(&cleartext_path).unwrap(), data);
        }
    }

    #[test]
    fn backup_decryption_rejects_missing_last_chunk() {
        let dir = tempfile::tempdir().unwrap();
        let encrypted_path = dir.path().join("backup.enc");
        let cleartext_path = dir.path().join("backup.zip");
        let pub_data = test_pub_data();
        let data = vec![42u8; 2 * BACKUP_BUFFER_LEN_ENCRYPT];
        let mut encrypted = Vec::new();
        encrypt_stream(&mut data.as_slice(), &mut encrypted, "password", &pub_data).unwrap();

        // ERA fork: told apart from a wrong password, see decrypt_stream
        for chunk_count in 0..=2 {
            let truncated = &encrypted[..chunk_count * BACKUP_BUFFER_LEN_DECRYPT];
            let mut source = ShortReads {
                data: truncated,
                interrupted: false,
            };
            let result = decrypt_stream(&mut source, &mut Vec::new(), "password", &pub_data);
            assert_matches!(result, Err(Error::IO { details }) if details.contains("truncated"));

            fs::write(&encrypted_path, truncated).unwrap();
            let result = decrypt_file(&encrypted_path, &cleartext_path, "password", &pub_data);
            assert_matches!(result, Err(Error::IO { details }) if details.contains("truncated"));
        }
    }

    // ERA fork: the decryption refuses a stream that ends without its final block, and the file
    // backups written before that still restore
    use crate::wallet::test::era_fixtures::{FIXTURE_PASSWORD, dir_listing, fixture_dir};

    const PASSWORD: &str = "password";

    fn pub_data() -> BackupPubData {
        BackupPubData {
            // cheap: what is under test is the stream, not the key derivation
            scrypt_params: ScryptParams::new(Some(4), Some(8), Some(1)),
            salt: s!("abcdefghijklmnopqrstuvwx"),
            nonce: s!("0123456789abcdefghi"),
            version: BACKUP_VERSION,
        }
    }

    #[test]
    fn a_backup_cut_short_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let clear = dir.path().join("clear");
        let sealed = dir.path().join("sealed");
        let cut = dir.path().join("cut");
        let opened = dir.path().join("opened");
        // no data, a byte, one and two whole blocks (their final block a tag alone), more
        for len in [0usize, 1, 239, 478, 1000] {
            let plain: Vec<u8> = (0..len).map(|i| (i * 7 + 3) as u8).collect();
            fs::write(&clear, &plain).unwrap();
            encrypt_file(&clear, &sealed, PASSWORD, &pub_data()).unwrap();
            decrypt_file(&sealed, &opened, PASSWORD, &pub_data()).unwrap();
            assert_eq!(fs::read(&opened).unwrap(), plain, "{len}");
            let bytes = fs::read(&sealed).unwrap();
            for at in 0..bytes.len() {
                fs::write(&cut, &bytes[..at]).unwrap();
                let result = decrypt_file(&cut, &opened, PASSWORD, &pub_data());
                if at % BACKUP_BUFFER_LEN_DECRYPT == 0 {
                    // every block there authenticates, the final one is missing
                    assert!(
                        matches!(result, Err(Error::IO { ref details }) if details.contains("truncated")),
                        "{len} cut at {at}: {result:?}"
                    );
                } else {
                    // a partial block does not authenticate
                    assert!(
                        matches!(result, Err(Error::WrongPassword)),
                        "{len} cut at {at}: {result:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn d82e21a_file_backup_still_restores() {
        // Wallet::backup at d82e21a, the rev the ERA app pinned before the check above
        let fixtures = fixture_dir("d82e21a");
        let fingerprint = fs::read_to_string(fixtures.join("vss_backup_fingerprint.txt")).unwrap();
        let root = tempfile::tempdir().unwrap();
        // restore_backup works next to the backup file: a copy, not the fixture
        let backup = root.path().join("seal").join("file_backup.bin");
        fs::create_dir_all(backup.parent().unwrap()).unwrap();
        fs::copy(fixtures.join("file_backup.bin"), &backup).unwrap();
        let target = root.path().join("data");
        restore_backup(
            backup.to_str().unwrap(),
            FIXTURE_PASSWORD,
            target.to_str().unwrap(),
        )
        .unwrap();
        // what d82e21a's own restore_backup made of it, and the lock file a restore leaves since
        // beta.9
        let listing = dir_listing(&target, &fingerprint);
        let (lock, restored): (Vec<&str>, Vec<&str>) = listing
            .lines()
            .partition(|l| l.ends_with(&format!("{fingerprint}/{WALLET_LOCK_FILE}")));
        assert_eq!(lock.len(), 1, "{listing}");
        assert_eq!(
            restored,
            fs::read_to_string(fixtures.join("file_backup_listing.txt"))
                .unwrap()
                .lines()
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_backup_file_with_a_short_nonce_is_an_error() {
        // restore_backup sliced the nonce of the file's public data, and panicked on a short one
        let dir = tempfile::tempdir().unwrap();
        let staging = dir.path().join("staging");
        fs::create_dir_all(&staging).unwrap();
        let mut short = pub_data();
        short.nonce = s!("short");
        fs::write(
            staging.join("backup.pub_data"),
            serde_json::to_string(&short).unwrap(),
        )
        .unwrap();
        fs::write(staging.join("backup.enc"), [0u8; 64]).unwrap();
        let backup = dir.path().join("seal").join("backup");
        fs::create_dir_all(backup.parent().unwrap()).unwrap();
        let logger = Logger::root(slog::Discard, o!());
        zip_dir(&staging, &backup, false, &logger).unwrap();
        let target = dir.path().join("data");
        let result = restore_backup(backup.to_str().unwrap(), PASSWORD, target.to_str().unwrap());
        assert!(matches!(result, Err(Error::Internal { .. })), "{result:?}");
    }

    // ERA fork: the tripwire of ERA.md section 7 on beta.8. The wallet of the d82e21a seal was
    // written on UTEXO's v0.3.0-beta.34 (its database holds UTEXO's two migrations, BDK lives in
    // bdk_db_watch_only, the RGB stock in rgb/): it has to open here, BDK's data and the RGB stock
    // migrated into rgb_lib_db, or every wallet the app holds would be refused after the update
    #[test]
    #[cfg(all(
        feature = "bdk_file_store_migration",
        feature = "rgb_fs_store_migration"
    ))]
    fn d82e21a_wallet_opens_on_this_base() {
        let fixtures = fixture_dir("d82e21a");
        let fingerprint = fs::read_to_string(fixtures.join("vss_backup_fingerprint.txt")).unwrap();
        let fingerprint = fingerprint.trim();
        let root = tempfile::tempdir().unwrap();
        let backup = root.path().join("seal").join("file_backup.bin");
        fs::create_dir_all(backup.parent().unwrap()).unwrap();
        fs::copy(fixtures.join("file_backup.bin"), &backup).unwrap();
        let target = root.path().join("data");
        restore_backup(
            backup.to_str().unwrap(),
            FIXTURE_PASSWORD,
            target.to_str().unwrap(),
        )
        .unwrap();
        let wallet_dir = target.join(fingerprint);
        let manifest_before =
            fs::read_to_string(wallet_dir.join(crate::wallet::core::WALLET_MANIFEST_FILE)).unwrap();

        let mut wallet = Wallet::load(target.to_str().unwrap(), fingerprint, None).unwrap();
        let descriptors = wallet.get_descriptors();
        let unspents = RgbWalletOpsOffline::list_unspents(&mut wallet, None, false, true).unwrap();
        drop(wallet);

        // the legacy stores were imported and retired
        assert!(!wallet_dir.join("rgb").exists());
        assert!(!wallet_dir.join("bdk_db_watch_only").exists());
        // a new watch-only wallet: its two descriptors, nothing received
        assert!(descriptors.colored.starts_with("tr(["), "{descriptors:?}");
        assert!(descriptors.vanilla.starts_with("tr(["), "{descriptors:?}");
        assert!(unspents.is_empty());
        // and it opens again, from the database alone
        let wallet = Wallet::load(target.to_str().unwrap(), fingerprint, None).unwrap();
        assert_eq!(wallet.get_descriptors().colored, descriptors.colored);
        assert_eq!(wallet.get_descriptors().vanilla, descriptors.vanilla);
        drop(wallet);
        // the manifest is the beta.34 one, still readable (rewritten only by Wallet::new)
        assert!(manifest_before.contains("\"vanilla_keychain\""));
    }

    /// The wallet of the d82e21a seal, restored under `root`: (data dir, fingerprint, wallet dir).
    #[cfg(feature = "rgb_fs_store_migration")]
    fn d82e21a_wallet(root: &Path) -> (PathBuf, String, PathBuf) {
        let fixtures = fixture_dir("d82e21a");
        let fingerprint = fs::read_to_string(fixtures.join("vss_backup_fingerprint.txt")).unwrap();
        let fingerprint = fingerprint.trim().to_string();
        let backup = root.join("seal").join("file_backup.bin");
        fs::create_dir_all(backup.parent().unwrap()).unwrap();
        fs::copy(fixtures.join("file_backup.bin"), &backup).unwrap();
        let target = root.join("data");
        restore_backup(
            backup.to_str().unwrap(),
            FIXTURE_PASSWORD,
            target.to_str().unwrap(),
        )
        .unwrap();
        let wallet_dir = target.join(&fingerprint);
        (target, fingerprint, wallet_dir)
    }

    /// Every entry under `wallet_dir` (a file with its bytes, a directory or a link as such), the
    /// log left out: a refused open still logs.
    #[cfg(feature = "rgb_fs_store_migration")]
    fn wallet_entries(wallet_dir: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
        WalkDir::new(wallet_dir)
            .into_iter()
            .map(|e| e.unwrap())
            // the lock (beta.9) is taken before the wallet is looked at, and its file stays
            .filter(|e| {
                e.file_name() != crate::wallet::utils::LOG_FILE && e.file_name() != WALLET_LOCK_FILE
            })
            .map(|e| {
                let path = e.path().strip_prefix(wallet_dir).unwrap();
                let bytes = e.file_type().is_file().then(|| fs::read(e.path()).unwrap());
                (format!("{}", path.display()), bytes)
            })
            // so is the folder of the transfers (beta.9), which an older wallet with none lacks:
            // empty, it says nothing of one
            .filter(|(path, _)| {
                path != TRANSFERS_DIR || fs::read_dir(wallet_dir.join(path)).unwrap().count() > 0
            })
            .collect()
    }

    // ERA fork (review S2): a legacy stock that cannot be migrated is refused before anything in
    // the wallet dir is written: the database keeps its migrations, BDK's legacy store its file,
    // rgb/ its files. Each kind of damage, on the d82e21a wallet (UTEXO's beta.34 layout)
    #[test]
    #[cfg(all(
        feature = "bdk_file_store_migration",
        feature = "rgb_fs_store_migration"
    ))]
    fn d82e21a_wallet_with_a_damaged_stock_is_refused_untouched() {
        type Damage = fn(&Path);
        let cases: [(&str, Damage, &str); 7] = [
            (
                "state.dat removed",
                |rgb| fs::remove_file(rgb.join("state.dat")).unwrap(),
                "missing",
            ),
            (
                "every stock file removed, in a wallet that was set up",
                |rgb| {
                    for name in ["stash.dat", "state.dat", "index.dat"] {
                        fs::remove_file(rgb.join(name)).unwrap();
                    }
                },
                "missing",
            ),
            (
                "stash.dat cut short",
                |rgb| {
                    let stash = fs::read(rgb.join("stash.dat")).unwrap();
                    fs::write(rgb.join("stash.dat"), &stash[..stash.len() / 2]).unwrap();
                },
                "cut_short",
            ),
            (
                "index.dat longer than its content",
                |rgb| {
                    let mut index = fs::read(rgb.join("index.dat")).unwrap();
                    index.push(0);
                    fs::write(rgb.join("index.dat"), index).unwrap();
                },
                "trailing",
            ),
            (
                "state.dat a directory",
                |rgb| {
                    fs::remove_file(rgb.join("state.dat")).unwrap();
                    fs::create_dir(rgb.join("state.dat")).unwrap();
                },
                "not_a_file",
            ),
            (
                "rgb a file",
                |rgb| {
                    fs::remove_dir_all(rgb).unwrap();
                    fs::write(rgb, b"not a stock").unwrap();
                },
                "not_a_file",
            ),
            (
                "rgb a symbolic link",
                |rgb| {
                    let moved = rgb.with_file_name("rgb.elsewhere");
                    fs::rename(rgb, &moved).unwrap();
                    std::os::unix::fs::symlink(&moved, rgb).unwrap();
                },
                "not_a_file",
            ),
        ];
        for (case, damage, kind) in cases {
            let root = tempfile::tempdir().unwrap();
            let (target, fingerprint, wallet_dir) = d82e21a_wallet(root.path());
            damage(&wallet_dir.join("rgb"));
            let before = wallet_entries(&wallet_dir);

            let result = Wallet::load(target.to_str().unwrap(), &fingerprint, None);
            let error = result.err().unwrap_or_else(|| panic!("{case}: opened"));
            assert!(
                matches!(&error, Error::RgbStockDamaged { kind: k, .. } if k == kind),
                "{case}: {error:?}"
            );
            assert_eq!(
                error.rgb_stock_damage().map(|k| k.code()),
                Some(kind),
                "{case}"
            );
            assert_eq!(wallet_entries(&wallet_dir), before, "{case}: written");
            assert!(wallet_dir.join("bdk_db_watch_only").exists(), "{case}");
        }
    }

    // ERA fork (review S2): a wallet just restored from a VSS backup reports the same refusal
    // against the backup, with its kind
    #[test]
    #[cfg(all(
        feature = "vss",
        feature = "bdk_file_store_migration",
        feature = "rgb_fs_store_migration"
    ))]
    fn d82e21a_restored_wallet_with_a_damaged_stock_is_refused_against_the_backup() {
        let root = tempfile::tempdir().unwrap();
        let (target, fingerprint, wallet_dir) = d82e21a_wallet(root.path());
        fs::remove_file(wallet_dir.join("rgb").join("index.dat")).unwrap();
        fs::write(wallet_dir.join(crate::wallet::vss::VSS_RESTORE_MARKER), b"").unwrap();

        let error = Wallet::load(target.to_str().unwrap(), &fingerprint, None)
            .err()
            .unwrap();
        assert_matches!(
            &error,
            Error::RestoredBackupInconsistent { details }
                if details == "RGB state (missing): index.dat missing"
        );
        assert_eq!(error.rgb_stock_damage(), Some(RgbStockDamage::Missing));
        assert!(wallet_dir.join("rgb").join("stash.dat").exists());
    }

    // ERA fork (review N6): what the old fork's file stock (CC-101) leaves behind does not stop
    // the migration: a store's `<file>.new` inside rgb/ is not read (the file next to it is the
    // version that was completely written) and goes with rgb/, a staging dir rgb.new/ (at most an
    // empty stock) and the runtime's lock of a killed process are swept. The wallet is d82e21a's:
    // the rev the app pins today (7a53485) writes rgb/ with the same rgb-ops (0.11.1-rc.11) and
    // strict encoding (1.0.2), whole files instead of field by field but the same bytes, and the
    // same database migrations and manifest; only these leftovers are its own
    #[test]
    #[cfg(all(
        feature = "bdk_file_store_migration",
        feature = "rgb_fs_store_migration"
    ))]
    fn d82e21a_wallet_with_file_stock_leftovers_migrates() {
        let root = tempfile::tempdir().unwrap();
        let (target, fingerprint, wallet_dir) = d82e21a_wallet(root.path());
        let rgb = wallet_dir.join("rgb");
        fs::write(rgb.join("stash.dat.new"), b"half a store").unwrap();
        fs::create_dir(wallet_dir.join("rgb.new")).unwrap();
        for name in ["stash.dat", "state.dat", "index.dat"] {
            fs::copy(rgb.join(name), wallet_dir.join("rgb.new").join(name)).unwrap();
        }
        fs::write(wallet_dir.join("rgb_runtime.lock"), b"").unwrap();

        let wallet = Wallet::load(target.to_str().unwrap(), &fingerprint, None).unwrap();
        drop(wallet);
        assert!(!rgb.exists());
        assert!(!wallet_dir.join("rgb.new").exists());
        assert!(!wallet_dir.join("rgb_runtime.lock").exists());
        assert!(!wallet_dir.join("rgb.deleting").exists());
        Wallet::load(target.to_str().unwrap(), &fingerprint, None).unwrap();
    }

    // ERA fork (review N6): an rgb/ holding no stock file in a wallet whose set-up never finished
    // (no manifest: the old fork's creation died before its stock was renamed into place) is no
    // stock to migrate: retired, and the wallet opens, and opens again
    #[test]
    #[cfg(all(
        feature = "bdk_file_store_migration",
        feature = "rgb_fs_store_migration"
    ))]
    fn an_unfinished_wallet_with_an_empty_rgb_dir_opens() {
        let root = tempfile::tempdir().unwrap();
        let (target, fingerprint, wallet_dir) = d82e21a_wallet(root.path());
        let wallet = Wallet::load(target.to_str().unwrap(), &fingerprint, None).unwrap();
        let (wallet_data, keys) = (wallet.get_wallet_data(), wallet.get_keys());
        drop(wallet);
        fs::remove_file(wallet_dir.join(crate::wallet::core::WALLET_MANIFEST_FILE)).unwrap();
        fs::create_dir(wallet_dir.join("rgb")).unwrap();
        fs::write(wallet_dir.join("rgb").join("index.dat.new"), b"a store's").unwrap();

        drop(Wallet::new(wallet_data.clone(), keys.clone()).unwrap());
        assert!(!wallet_dir.join("rgb").exists());
        drop(Wallet::new(wallet_data, keys).unwrap());
    }
}
