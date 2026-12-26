use super::*;

impl Storage {
    /// A synchronised document that lost a file is taken again from the server: merging
    /// what is left would pass the missing part off as removed.
    pub(super) fn forget_gutted(&self, slug: &str) {
        if self.cfg.targets(slug).is_empty() {
            return;
        }
        for doc in [slug.to_string(), years::doc(slug, self.cfg.year)] {
            if layout::missing(&self.cfg, &doc).is_some() {
                shared::forget_base(&self.cfg, &doc);
            }
        }
    }
}
