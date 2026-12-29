use super::{AppAccountView, AppAccounts, account_id, create_private_dir, write_private};
use crate::siwc::{self, Registration, Tokens};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::future::Future;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const STORE_ERROR: &str = "Couldn't access this machine's ChatGPT plan credentials.";
const RECONNECT: &str = "Reconnect the ChatGPT plan account to continue.";
const RENEW_REFUSED_EVERY: Duration = Duration::from_secs(10 * 60);

#[derive(Default, serde::Deserialize, serde::Serialize)]
pub(super) struct Profile {
    registration: Option<Registration>,
    tokens: Option<Tokens>,
    generation: Option<Uuid>,
    #[serde(default)]
    login_epoch: Option<Uuid>,
}

fn can_infer(tokens: &Tokens) -> bool {
    !tokens.access_token.is_empty()
        && !tokens.refresh_token.is_empty()
        && tokens.allows_direct_usage()
}

impl Profile {
    pub(super) fn connected(&self) -> bool {
        self.registration.is_some() && self.tokens.as_ref().is_some_and(can_infer)
    }
}

pub(crate) struct PlanLease {
    pub generation: Uuid,
    pub token: openremote_core::EndpointSecret,
    _hold: File,
}

impl AppAccounts {
    fn plan_dir(&self) -> PathBuf {
        self.root.join("chatgpt-plan")
    }

    fn plan_path(&self, id: Uuid) -> PathBuf {
        self.plan_dir().join(format!("{id}.session"))
    }

    pub(super) fn plan_exists(&self, id: Uuid) -> bool {
        self.plan_path(id)
            .symlink_metadata()
            .is_ok_and(|m| !m.is_dir())
    }

    pub(crate) fn is_plan(&self, id: &str) -> bool {
        account_id(id).is_ok_and(|id| self.plan_exists(id))
    }

    fn checked_plan_dir(&self) -> Result<PathBuf, String> {
        let dir = self.plan_dir();
        create_private_dir(&self.root).map_err(|_| STORE_ERROR)?;
        if dir.symlink_metadata().is_err() {
            create_private_dir(&dir).map_err(|_| STORE_ERROR)?;
        }
        let canonical = dir.canonicalize().map_err(|_| STORE_ERROR)?;
        if self
            .resolved_root()
            .is_none_or(|root| root.join("chatgpt-plan") != canonical)
        {
            return Err(STORE_ERROR.into());
        }
        Ok(canonical)
    }

    fn try_plan_lock(&self, key: &str) -> Result<Option<File>, String> {
        let path = self.checked_plan_dir()?.join(format!("{key}.lock"));
        if path
            .symlink_metadata()
            .is_ok_and(|m| !m.file_type().is_file())
        {
            return Err(STORE_ERROR.into());
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|_| STORE_ERROR)?;
        match fs2::FileExt::try_lock_exclusive(&file) {
            Ok(()) => Ok(Some(file)),
            Err(error) if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                Ok(None)
            }
            Err(_) => Err(STORE_ERROR.into()),
        }
    }

    async fn plan_lock(&self, id: Uuid) -> Result<File, String> {
        let key = id.to_string();
        tokio::time::timeout(Duration::from_secs(45), async {
            loop {
                if let Some(file) = self.try_plan_lock(&key)? {
                    return Ok(file);
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
        .await
        .map_err(|_| "This ChatGPT plan account is busy. Try again.")?
    }

    fn plain_read(path: &Path) -> Result<Vec<u8>, String> {
        let md = path.symlink_metadata().map_err(|_| STORE_ERROR)?;
        if !md.file_type().is_file() || path.canonicalize().is_err() {
            return Err(STORE_ERROR.into());
        }
        let mut contents = Vec::new();
        File::open(path)
            .map_err(|_| STORE_ERROR)?
            .take(256 * 1024 + 1)
            .read_to_end(&mut contents)
            .map_err(|_| STORE_ERROR)?;
        if contents.len() > 256 * 1024 {
            return Err(STORE_ERROR.into());
        }
        Ok(contents)
    }

    pub(super) fn read_plan(&self, id: Uuid) -> Result<Profile, String> {
        let path = self.checked_plan_dir()?.join(format!("{id}.session"));
        let bytes = protected::open(&Self::plain_read(&path)?)?;
        serde_json::from_slice(&bytes).map_err(|_| STORE_ERROR.into())
    }

    fn save_plan(&self, id: Uuid, profile: &Profile) -> Result<(), String> {
        let dir = self.checked_plan_dir()?;
        let bytes = serde_json::to_vec(profile).map_err(|_| STORE_ERROR)?;
        let protected = protected::seal(&bytes)?;
        // Unique scratch name avoids following a stale or pre-planted .tmp.
        let staging = dir.join(format!("{}.stage", Uuid::new_v4()));
        write_private(&staging, &protected).map_err(|_| STORE_ERROR)?;
        let result = fs::rename(&staging, dir.join(format!("{id}.session")));
        if result.is_err() {
            let _ = fs::remove_file(&staging);
        }
        result.map_err(|_| STORE_ERROR.into())
    }

    pub(crate) fn begin_plan(
        &self,
        id: &str,
    ) -> Result<(siwc::PendingSignIn, Option<Uuid>), String> {
        let _guard = self.lock()?;
        let id = account_id(id)?;
        let registry = self.load()?;
        let row = self.live(&registry, id)?;
        if row.provider_identity.is_some() || row.connected {
            return Err("Add a separate App account to use a ChatGPT plan.".into());
        }
        let _profile = self
            .try_plan_lock(&id.to_string())?
            .ok_or("This ChatGPT plan account is busy. Try again.")?;
        let _host = self
            .try_plan_lock("installation")?
            .ok_or("This machine is setting up ChatGPT sign-in. Try again.")?;
        let dir = self.checked_plan_dir()?;
        let host_path = dir.join("host-id");
        let host_id = match host_path.symlink_metadata() {
            Ok(_) => {
                let bytes = Self::plain_read(&host_path)?;
                let host = String::from_utf8(bytes).map_err(|_| STORE_ERROR)?;
                let uuid = host
                    .strip_prefix("urn:uuid:")
                    .and_then(|id| Uuid::parse_str(id).ok());
                if uuid.is_none_or(|id| id.get_version_num() != 4) {
                    return Err(STORE_ERROR.into());
                }
                host
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let host = format!("urn:uuid:{}", Uuid::new_v4());
                write_private(&host_path, host.as_bytes()).map_err(|_| STORE_ERROR)?;
                host
            }
            Err(_) => return Err(STORE_ERROR.into()),
        };
        let profile = if self.plan_exists(id) {
            self.read_plan(id)?
        } else {
            let empty = Profile::default();
            self.save_plan(id, &empty)?;
            empty
        };
        let reconnect_for_consent = !profile.connected() && profile.registration.is_some();
        let epoch = profile.login_epoch;
        let pending = if reconnect_for_consent {
            siwc::begin_reconsent(&host_id, profile.registration.ok_or(STORE_ERROR)?)
        } else {
            siwc::begin(&host_id, profile.registration)
        };
        pending
            .map(|pending| (pending, epoch))
            .map_err(|err| err.to_string())
    }

    pub(crate) async fn complete_plan(
        &self,
        id: &str,
        expected_epoch: Option<Uuid>,
        registration: Registration,
        tokens: Tokens,
    ) -> Result<(), String> {
        let id = account_id(id)?;
        let _serial = self.plan_lock(id).await?;
        let _guard = self.lock()?;
        let mut current = self.read_plan(id)?;
        if current.login_epoch != expected_epoch {
            return Err("This sign-in is no longer current. Try again.".into());
        }
        if current.registration.as_ref().is_some_and(|existing| {
            existing.client_id != registration.client_id
                || existing.issuer != registration.issuer
                || existing.subject != registration.subject
        }) {
            return Err("Reconnect with the original ChatGPT account and workspace.".into());
        }
        // A successful identity-only consent must not replace a working grant.
        if !can_infer(&tokens) && current.connected() {
            return Err(
                "ChatGPT plan permission wasn't granted. Your active connection was kept.".into(),
            );
        }
        current.registration = Some(registration);
        current.tokens = Some(tokens);
        current.generation = Some(Uuid::new_v4());
        current.login_epoch = Some(Uuid::new_v4());
        let ready = current.connected();
        let home = self.home(id);
        create_private_dir(&self.homes()).map_err(|_| STORE_ERROR)?;
        create_private_dir(&home).map_err(|_| STORE_ERROR)?;
        self.save_plan(id, &current)?;
        if !ready {
            return Err("Identity verified, but ChatGPT plan usage wasn't approved. Try again and allow plan usage.".into());
        }
        Ok(())
    }

    pub(crate) async fn lease(&self, account: &str) -> Result<Option<PlanLease>, String> {
        self.lease_with(account, None, |registration, tokens| async move {
            siwc::refresh(&registration, &tokens).await
        })
        .await
    }

    /// A lease after ChatGPT refused `refused`, a token that had not ended.
    /// Renewing it finds out whether the whole sign-in ended.
    pub(crate) async fn lease_after_refusal(
        &self,
        account: &str,
        refused: &openremote_core::EndpointSecret,
    ) -> Result<Option<PlanLease>, String> {
        let refused = refused.expose_secret();
        self.lease_with(account, Some(refused), |registration, tokens| async move {
            siwc::refresh(&registration, &tokens).await
        })
        .await
    }

    /// Whether a refused token may be renewed now. A console asks for a list
    /// every few seconds until it has one, which must not renew each time.
    pub(crate) fn may_renew_refused(&self, account: &str) -> bool {
        static RENEWED: Mutex<BTreeMap<String, Instant>> = Mutex::new(BTreeMap::new());
        let mut renewed = RENEWED.lock().unwrap_or_else(PoisonError::into_inner);
        if renewed
            .get(account)
            .is_some_and(|at| at.elapsed() < RENEW_REFUSED_EVERY)
        {
            return false;
        }
        renewed.insert(account.to_string(), Instant::now());
        true
    }

    /// The access token for one request. The account's lock is taken only to
    /// renew a token that is about to end.
    pub(crate) async fn token(
        &self,
        account: &str,
    ) -> Result<Option<openremote_core::EndpointSecret>, String> {
        let id = account_id(account)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |age| age.as_secs());
        // Another process may be replacing the file: the lease waits for it.
        let fresh = self
            .read_plan(id)
            .ok()
            .filter(|_| self.plan_exists(id))
            .filter(Profile::connected)
            .and_then(|profile| profile.tokens)
            .filter(|tokens| tokens.expires_at > now + 180);
        if let Some(tokens) = fresh {
            return Ok(Some(openremote_core::EndpointSecret::new(
                tokens.access_token,
            )));
        }
        Ok(self.lease(account).await?.map(|lease| lease.token.clone()))
    }

    async fn lease_with<F, Fut>(
        &self,
        account: &str,
        refused: Option<&str>,
        refresh: F,
    ) -> Result<Option<PlanLease>, String>
    where
        F: FnOnce(Registration, Tokens) -> Fut,
        Fut: Future<Output = Result<Tokens, siwc::Error>>,
    {
        let id = account_id(account)?;
        if !self.plan_exists(id) {
            return Ok(None);
        }
        let hold = self.plan_lock(id).await?;
        let mut profile = self.read_plan(id)?;
        if !profile.connected() {
            return Err(RECONNECT.into());
        }
        let registration = profile.registration.as_ref().ok_or(RECONNECT)?;
        let tokens = profile.tokens.as_ref().ok_or(RECONNECT)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |age| age.as_secs());
        // Another caller may have replaced the refused token already.
        if tokens.expires_at <= now + Duration::from_secs(180).as_secs()
            || refused == Some(tokens.access_token.as_str())
        {
            match refresh(registration.clone(), tokens.clone()).await {
                Ok(tokens) if can_infer(&tokens) => {
                    profile.tokens = Some(tokens);
                    profile.generation = Some(Uuid::new_v4());
                    self.save_plan(id, &profile)?;
                }
                Ok(tokens) => {
                    profile.tokens = Some(tokens);
                    profile.generation = None;
                    self.save_plan(id, &profile)?;
                    return Err(RECONNECT.into());
                }
                Err(siwc::Error::SessionInvalid | siwc::Error::ClientInvalid) => {
                    profile.tokens = None;
                    profile.generation = None;
                    self.save_plan(id, &profile)?;
                    return Err(RECONNECT.into());
                }
                Err(err) => return Err(err.to_string()),
            }
        }
        let token = profile.tokens.ok_or(RECONNECT)?.access_token;
        Ok(Some(PlanLease {
            generation: profile.generation.ok_or(RECONNECT)?,
            token: openremote_core::EndpointSecret::new(token),
            _hold: hold,
        }))
    }

    pub(super) async fn erase_plan(&self, id: Uuid) -> Result<Option<super::PlanGrant>, String> {
        if !self.plan_exists(id) {
            return Ok(None);
        }
        let _serial = self.plan_lock(id).await?;
        // An unreadable profile has nothing left to revoke, and still goes.
        let grant = self.read_plan(id).ok().and_then(|profile| {
            let tokens = profile.tokens?;
            (!tokens.refresh_token.is_empty())
                .then_some((profile.registration?, tokens.refresh_token))
        });
        self.erase_plan_file(id)?;
        Ok(grant)
    }

    pub(super) fn erase_plan_file(&self, id: Uuid) -> Result<(), String> {
        match fs::remove_file(self.plan_path(id)) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(STORE_ERROR.into()),
            _ => Ok(()),
        }
    }

    pub(crate) async fn disconnect_plan(
        &self,
        account: &str,
        label: Option<&str>,
    ) -> Result<(AppAccountView, Option<(Registration, String)>), String> {
        let id = account_id(account)?;
        // Validate the rename before clearing or revoking the account.
        if let Some(label) = label {
            super::valid_label(label)?;
        }
        let _serial = self.plan_lock(id).await?;
        let mut profile = self.read_plan(id)?;
        let tokens = profile.tokens.take();
        profile.generation = None;
        profile.login_epoch = Some(Uuid::new_v4());
        self.save_plan(id, &profile)?;
        // Stop using this session locally even if remote revocation fails.
        let view = self.update(account, label, false)?;
        let revoke = profile
            .registration
            .zip(tokens)
            .filter(|(_, tokens)| !tokens.refresh_token.is_empty())
            .map(|(registration, tokens)| (registration, tokens.refresh_token));
        Ok((view, revoke))
    }
}

#[cfg(not(windows))]
mod protected {
    // Private directory and atomic owner-only file (0700/0600 on Unix).
    pub fn seal(data: &[u8]) -> Result<Vec<u8>, String> {
        Ok(data.to_vec())
    }

    pub fn open(data: &[u8]) -> Result<Vec<u8>, String> {
        seal(data)
    }
}

#[cfg(windows)]
mod protected {
    use super::STORE_ERROR;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    pub fn seal(data: &[u8]) -> Result<Vec<u8>, String> {
        transform(data, true)
    }

    pub fn open(data: &[u8]) -> Result<Vec<u8>, String> {
        transform(data, false)
    }

    #[allow(unsafe_code)]
    fn transform(data: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
        use std::ptr::{null, null_mut};
        let size = u32::try_from(data.len()).map_err(|_| STORE_ERROR)?;
        let input = CRYPT_INTEGER_BLOB {
            cbData: size,
            pbData: data.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };
        // DPAPI allocates output. The caller owns that allocation and releases
        // it with LocalFree; the input remains alive throughout the call.
        unsafe {
            let ok = if encrypt {
                CryptProtectData(
                    &input,
                    null(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            } else {
                CryptUnprotectData(
                    &input,
                    null_mut(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            };
            if ok == 0 || output.pbData.is_null() {
                return Err(STORE_ERROR.into());
            }
            let result = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
            let bytes = result.to_vec();
            result.fill(0);
            LocalFree(output.pbData.cast());
            Ok(bytes)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn open(data_dir: &Path) -> AppAccounts {
        AppAccounts::open(
            data_dir,
            crate::app_accounts::apps::adapter("codex").unwrap(),
        )
    }

    fn registration() -> Registration {
        Registration {
            client_id: "fixture-client".into(),
            issuer: "https://auth.openai.com".into(),
            subject: "fixture-user".into(),
            email: None,
        }
    }

    fn tokens(access: &str, expires_at: u64) -> Tokens {
        Tokens {
            access_token: access.into(),
            refresh_token: "fixture-refresh".into(),
            id_token: "fixture-id".into(),
            scopes: vec![siwc::DIRECT_SCOPE.into()],
            expires_at,
        }
    }

    #[tokio::test]
    async fn refresh_rotates_once_across_two_store_handles_and_disconnect_retires_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        let other = open(dir.path());
        let id = store.create("Work").unwrap().id;
        let (_pending, epoch) = store.begin_plan(&id).unwrap();
        store
            .complete_plan(&id, epoch, registration(), tokens("old-bearer", 0))
            .await
            .unwrap();
        assert_eq!(store.list().unwrap()[0].auth_kind, Some("chatgpt_plan"));
        assert!(!store.resolve(&id).unwrap().join("auth.json").exists());
        #[cfg(windows)]
        assert!(
            !fs::read(store.plan_path(account_id(&id).unwrap()))
                .unwrap()
                .windows(b"old-bearer".len())
                .any(|bytes| bytes == b"old-bearer")
        );
        let calls = AtomicUsize::new(0);
        let refresh = |_: Registration, _: Tokens| async {
            calls.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(80)).await;
            Ok(tokens("new-bearer", u64::MAX))
        };
        let (first, second) = tokio::join!(
            async {
                let lease = store.lease_with(&id, None, refresh).await.unwrap().unwrap();
                assert_eq!(lease.token.expose_secret(), "new-bearer");
                lease.generation
            },
            async {
                let lease = other.lease_with(&id, None, refresh).await.unwrap().unwrap();
                assert_eq!(lease.token.expose_secret(), "new-bearer");
                lease.generation
            }
        );
        assert_eq!(first, second);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let (view, revoke) = other.disconnect_plan(&id, None).await.unwrap();
        assert_eq!(view.status, "disconnected");
        assert_eq!(revoke.unwrap().1, "fixture-refresh");
        assert!(store.lease_with(&id, None, refresh).await.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(
            store
                .begin_sign_in(&id, &Uuid::new_v4().to_string())
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_refused_token_is_renewed_once_and_a_refused_renewal_signs_the_account_out() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        let id = store.create("Plan").unwrap().id;
        let (_pending, epoch) = store.begin_plan(&id).unwrap();
        store
            .complete_plan(&id, epoch, registration(), tokens("refused", u64::MAX))
            .await
            .unwrap();
        let calls = AtomicUsize::new(0);
        let renew = |_: Registration, _: Tokens| async {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(tokens("renewed", u64::MAX))
        };
        for _ in 0..2 {
            let lease = store.lease_with(&id, Some("refused"), renew).await;
            assert_eq!(lease.unwrap().unwrap().token.expose_secret(), "renewed");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let offline = |_: Registration, _: Tokens| async { Err(siwc::Error::Unavailable) };
        let failed = store.lease_with(&id, Some("renewed"), offline).await;
        assert!(failed.is_err());
        assert_eq!(store.list().unwrap()[0].status, "ready");
        let ended = |_: Registration, _: Tokens| async { Err(siwc::Error::SessionInvalid) };
        let refused = store.lease_with(&id, Some("renewed"), ended).await;
        assert!(refused.is_err());
        assert_eq!(store.list().unwrap()[0].status, "disconnected");
        assert!(store.may_renew_refused(&id));
        assert!(!store.may_renew_refused(&id));
    }

    #[tokio::test]
    async fn a_request_token_waits_for_no_chat_that_holds_the_account() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        let id = store.create("Plan").unwrap().id;
        assert!(store.token(&id).await.unwrap().is_none());
        let (_pending, epoch) = store.begin_plan(&id).unwrap();
        store
            .complete_plan(&id, epoch, registration(), tokens("live", u64::MAX))
            .await
            .unwrap();
        let held = store.lease(&id).await.unwrap().unwrap();
        let asked = tokio::time::timeout(Duration::from_secs(5), store.token(&id));
        let token = asked.await.expect("no wait").unwrap().unwrap();
        assert_eq!(token.expose_secret(), "live");
        drop(held);
        store.disconnect_plan(&id, None).await.unwrap();
        assert!(store.token(&id).await.is_err());
    }

    #[tokio::test]
    async fn deleting_a_plan_account_hands_back_the_grant_to_revoke() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        let id = store.create("Plan").unwrap().id;
        let (_pending, epoch) = store.begin_plan(&id).unwrap();
        store
            .complete_plan(&id, epoch, registration(), tokens("live", u64::MAX))
            .await
            .unwrap();
        assert_eq!(store.delete(&id).unwrap().auth_kind, Some("chatgpt_plan"));
        let grant = store.erase_sign_in(&id).await.unwrap().unwrap();
        assert_eq!(grant.1, "fixture-refresh");
        assert!(!store.is_plan(&id));
        assert!(store.begin_plan(&id).is_err());
        assert!(
            store
                .complete_plan(&id, epoch, registration(), tokens("stale", u64::MAX))
                .await
                .is_err()
        );
        assert!(store.list().unwrap().is_empty());
    }

    #[tokio::test]
    async fn declined_scope_does_not_replace_live_credentials_and_stale_consent_cannot_reconnect() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        let id = store.create("Plan").unwrap().id;
        let (_pending, epoch) = store.begin_plan(&id).unwrap();
        store
            .complete_plan(&id, epoch, registration(), tokens("first", u64::MAX))
            .await
            .unwrap();
        let (_pending, epoch) = store.begin_plan(&id).unwrap();
        let mut no_grant = tokens("not-allowed", u64::MAX);
        no_grant.scopes.clear();
        assert!(
            store
                .complete_plan(&id, epoch, registration(), no_grant)
                .await
                .is_err()
        );
        {
            let lease = store.lease(&id).await.unwrap().unwrap();
            assert_eq!(lease.token.expose_secret(), "first");
        }
        store.disconnect_plan(&id, None).await.unwrap();
        assert!(
            store
                .complete_plan(&id, epoch, registration(), tokens("stale", u64::MAX))
                .await
                .is_err()
        );
        assert!(store.lease(&id).await.is_err());
    }
}
