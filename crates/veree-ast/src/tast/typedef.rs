//! Type definitions: structs, sum types and distinct types.

use super::{FnId, Ty};

#[derive(Clone, Debug)]
pub struct FieldDef {
    pub name: String,
    pub ty: Ty,
}

#[derive(Clone, Debug)]
pub struct VariantDef {
    pub name: String,
    pub fields: Vec<FieldDef>,
}

#[derive(Clone, Debug)]
pub enum TypeDef {
    Struct {
        name: String,
        fields: Vec<FieldDef>,
    },
    Sum {
        name: String,
        variants: Vec<VariantDef>,
    },
    Distinct {
        name: String,
        base: Ty,
        /// Set for a refinement type (`type Percent = i64 where self <=
        /// 100`): a value of the base type becomes one where it is
        /// expected, after its predicate is checked, and a value of it is
        /// read as the base type.
        refine: Option<Refinement>,
    },
}

/// The fact a refinement type adds to its base type.
#[derive(Clone, Debug)]
pub struct Refinement {
    /// The predicate as a function from the base type (`self`) to bool.
    pub pred: FnId,
    /// Its source text, for messages.
    pub text: String,
}

impl TypeDef {
    pub fn name(&self) -> &str {
        match self {
            TypeDef::Struct { name, .. }
            | TypeDef::Sum { name, .. }
            | TypeDef::Distinct { name, .. } => name,
        }
    }
}
