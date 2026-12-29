//! Le nom sous lequel chaque valeur énumérée est écrite en base. Ces noms sont figés : des projets
//! existants les contiennent, et les contraintes `CHECK` de `schema.rs` les énumèrent.

use crate::TransactionStatus;
use crate::sql::{Result, Value, corrupt};
use archibald_core::{
    ClassKind, HttpMethod, IoDirection, LinkKind, MetadataScope, Passing, SystemKind,
};

pub(crate) trait StoredName: Sized {
    /// Un nom inconnu (fichier abîmé ou hostile) est une erreur, jamais une valeur par défaut.
    fn from_stored_name(name: &str) -> Result<Self>;
}

/// Écrit les deux sens d'une même table de noms : ils ne peuvent pas se contredire, et le
/// compilateur réclame un nom pour chaque nouvelle variante.
macro_rules! stored_names {
    ($ty:ident, $what:literal, { $($variant:ident => $name:literal),+ $(,)? }) => {
        impl From<$ty> for Value {
            fn from(value: $ty) -> Self {
                match value {
                    $($ty::$variant => $name.into(),)+
                }
            }
        }

        impl StoredName for $ty {
            fn from_stored_name(name: &str) -> Result<Self> {
                match name {
                    $($name => Ok(Self::$variant),)+
                    other => Err(corrupt(format!(concat!("unknown ", $what, " {:?}"), other))),
                }
            }
        }
    };
}

stored_names!(SystemKind, "system kind", {
    Standard => "standard",
    Application => "application",
    External => "external",
    Action => "action",
    Task => "task",
    HttpEndpoint => "http_endpoint",
    HttpCall => "http_call",
    File => "file",
    Message => "message",
    Notification => "notification",
    Reference => "reference",
});

stored_names!(HttpMethod, "HTTP method", {
    Unspecified => "unspecified",
    Get => "get",
    Post => "post",
    Put => "put",
    Patch => "patch",
    Delete => "delete",
    Head => "head",
    Options => "options",
});

stored_names!(ClassKind, "class kind", {
    Class => "class",
    Struct => "struct",
    Enumeration => "enumeration",
    Interface => "interface",
    Trait => "trait",
});

stored_names!(Passing, "passing mode", {
    Unspecified => "unspecified",
    Copy => "copy",
    Reference => "reference",
});

stored_names!(IoDirection, "direction", {
    Input => "input",
    Output => "output",
});

stored_names!(LinkKind, "link kind", {
    Url => "url",
    LocalPath => "local_path",
});

stored_names!(MetadataScope, "field scope", {
    Descendants => "descendants",
    Own => "own",
});

stored_names!(TransactionStatus, "transaction status", {
    Open => "open",
    Submitted => "submitted",
    Applied => "applied",
    Discarded => "discarded",
});
