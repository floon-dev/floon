//! Who syncs on this computer: the person, the audiences of their
//! versions, and this computer.

use super::{audience::Audience, record::Synced};

/// Who syncs here: the person, their audiences, and this computer.
#[derive(Debug, Clone)]
pub(crate) struct Me {
    pub person: String,
    pub computer: String,
    pub computer_name: String,
    /// Their own computers.
    private: Audience,
}

impl Me {
    pub(crate) fn new(identity: &sync::Identity, computer: String, computer_name: String) -> Self {
        Self {
            person: identity.person.clone(),
            computer,
            computer_name,
            private: Audience::private(&identity.person, &identity.key),
        }
    }

    /// The audience the versions of `synced` are kept for. Only the
    /// person's own computers, until Team sync.
    pub(crate) fn audience(&self, _synced: &Synced) -> &Audience {
        &self.private
    }

    /// The audience whose version `reference` is, if one of the person's.
    pub(crate) fn audience_of(&self, reference: &str) -> Option<&Audience> {
        self.audiences().find(|audience| audience.owns(reference))
    }

    /// Every audience whose versions this person lists.
    pub(crate) fn audiences(&self) -> impl Iterator<Item = &Audience> {
        std::iter::once(&self.private)
    }
}
