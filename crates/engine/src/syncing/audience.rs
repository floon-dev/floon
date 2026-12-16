//! Who can read a version: where on the remote it is kept, and how it is
//! sealed. Private versions are the person's own, sealed with their sync
//! key, under `refs/floon/me/<person>/`. Team sync adds an audience of
//! its own, here and nowhere else (see `docs/sync.md`, *Seams for
//! later*).

use sync::{Sealing, SyncKey};

/// Where an audience's versions are kept, and how they are sealed.
#[derive(Debug, Clone)]
pub(crate) struct Audience {
    /// The refs of its versions: `<prefix>/<session>/<version>`.
    prefix: String,
    sealing: Sealing,
}

impl Audience {
    /// The person's own computers.
    pub(crate) fn private(person: &str, key: &SyncKey) -> Self {
        Self { prefix: format!("refs/floon/me/{person}"), sealing: Sealing::private(key) }
    }

    /// The prefix of the refs of its versions.
    pub(crate) fn prefix(&self) -> &str {
        &self.prefix
    }

    /// The ref of `version` of `session`.
    pub(crate) fn reference(&self, session: &str, version: &str) -> String {
        format!("{}/{session}/{version}", self.prefix)
    }

    /// Whether `reference` is one of its versions.
    pub(crate) fn owns(&self, reference: &str) -> bool {
        reference.strip_prefix(&self.prefix).is_some_and(|rest| rest.starts_with('/'))
    }

    pub(crate) fn sealing(&self) -> &Sealing {
        &self.sealing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_private_audience_names_and_owns_its_refs() {
        let identity = sync::Identity::generate();
        let audience = Audience::private(&identity.person, &identity.key);
        let reference = audience.reference("s", "v");
        assert_eq!(reference, format!("refs/floon/me/{}/s/v", identity.person));
        assert!(audience.owns(&reference));
        assert!(!audience.owns(&format!("refs/floon/me/{}x/s/v", identity.person)));
        assert!(!audience.owns("refs/floon/team/s/v"));
    }
}
