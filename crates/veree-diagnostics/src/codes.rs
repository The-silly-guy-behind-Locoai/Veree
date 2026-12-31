//! Every diagnostic code, in one place. Codes are stable: never renumber or
//! reuse one. Add new codes at the end of their range.
//!
//! - V00xx: lexer and parser (syntax)
//! - V01xx: checker (names, types, one-way rules)
//! - V02xx: formatting

/// A stable diagnostic code and a short snake_case name for its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Code {
    pub id: &'static str,
    pub kind: &'static str,
}

const fn code(id: &'static str, kind: &'static str) -> Code {
    Code { id, kind }
}

// ---- Syntax (lexer and parser) ----
pub const TAB: Code = code("V0001", "tab_character");
pub const BAD_INDENT: Code = code("V0002", "bad_indentation");
pub const BAD_CHAR: Code = code("V0003", "unexpected_character");
pub const UNTERMINATED_STRING: Code = code("V0004", "unterminated_string");
pub const BAD_ESCAPE: Code = code("V0005", "invalid_escape");
pub const BAD_NUMBER: Code = code("V0006", "invalid_number");
pub const BAD_INTERPOLATION: Code = code("V0007", "invalid_interpolation");
pub const EXPECTED: Code = code("V0010", "unexpected_token");
pub const NO_WHILE: Code = code("V0011", "while_loop");
pub const BAD_CASING: Code = code("V0012", "wrong_name_casing");
pub const RESERVED: Code = code("V0013", "reserved_keyword");
pub const MISPLACED_CONTRACT: Code = code("V0014", "misplaced_contract");
pub const BLOCK_EXPR_POSITION: Code = code("V0015", "block_expression_position");
pub const MISPLACED_COMMENT: Code = code("V0016", "misplaced_comment");
pub const BAD_ASSIGN_TARGET: Code = code("V0017", "invalid_assignment_target");
pub const MIXED_ARGS: Code = code("V0018", "mixed_named_and_positional_arguments");
pub const NO_INCREMENT: Code = code("V0019", "increment_operator");
pub const NO_TERNARY: Code = code("V0020", "ternary_operator");

// ---- Checker ----
pub const UNKNOWN_NAME: Code = code("V0100", "unknown_name");
pub const UNKNOWN_TYPE: Code = code("V0101", "unknown_type");
pub const DUPLICATE: Code = code("V0102", "duplicate_definition");
pub const TYPE_MISMATCH: Code = code("V0103", "type_mismatch");
pub const ARG_COUNT: Code = code("V0104", "wrong_argument_count");
pub const IMMUTABLE: Code = code("V0105", "assign_to_immutable");
pub const NON_EXHAUSTIVE: Code = code("V0106", "non_exhaustive_match");
pub const WILDCARD_OWN_SUM: Code = code("V0107", "wildcard_on_own_sum_type");
pub const FINAL_RETURN: Code = code("V0108", "final_return");
pub const STRING_PLUS: Code = code("V0109", "plus_on_strings");
pub const MIXED_NUMERIC: Code = code("V0110", "implicit_conversion");
pub const LOSSY_CONVERSION: Code = code("V0111", "lossy_conversion");
pub const UNUSED_RESULT: Code = code("V0112", "unused_result");
pub const SHADOWING: Code = code("V0113", "shadowed_name");
pub const UNKNOWN_FIELD: Code = code("V0114", "unknown_field");
pub const BAD_FIELDS: Code = code("V0115", "wrong_fields");
pub const CANNOT_INFER: Code = code("V0116", "cannot_infer_type");
pub const CONTRACT_ONLY: Code = code("V0117", "contract_only_expression");
pub const LOOP_ONLY: Code = code("V0118", "outside_loop");
pub const RECURSIVE_TYPE: Code = code("V0119", "recursive_type");
pub const BAD_MAIN: Code = code("V0120", "bad_main");
pub const BAD_CALL: Code = code("V0121", "invalid_call");
pub const BAD_OPERAND: Code = code("V0122", "invalid_operand");
pub const UNREACHABLE_ARM: Code = code("V0123", "unreachable_match_arm");
pub const INT_RANGE: Code = code("V0124", "integer_literal_out_of_range");
pub const BAD_PATTERN: Code = code("V0125", "invalid_pattern");
pub const BAD_MATCH: Code = code("V0126", "invalid_match");
pub const PRIVATE: Code = code("V0127", "private_item");
pub const BAD_MODULE: Code = code("V0128", "bad_module");
pub const UNKNOWN_EFFECT: Code = code("V0129", "unknown_effect");
pub const UNDECLARED_EFFECT: Code = code("V0130", "undeclared_effect");
pub const UNUSED_EFFECT: Code = code("V0131", "unused_effect");
pub const INFERRED_EFFECT: Code = code("V0132", "effect_on_private_fn");
pub const IMPURE_CONTRACT: Code = code("V0133", "impure_contract");
pub const MISSING_IMPL: Code = code("V0134", "missing_impl");
pub const USE_OF_MOVED: Code = code("V0135", "use_of_moved_value");
pub const BAD_BORROW: Code = code("V0136", "invalid_borrow");
pub const FLOAT_EQUALITY: Code = code("V0137", "float_equality");
pub const LINEAR: Code = code("V0138", "linear_value");
pub const SECRET_LEAK: Code = code("V0139", "secret_leak");
pub const RESOURCE: Code = code("V0140", "resource_contract");
pub const PROOF_LEVEL: Code = code("V0141", "proof_level");
pub const UNUSED: Code = code("V0142", "unused");
pub const STUB: Code = code("V0143", "stub");
pub const FILLER_COMMENT: Code = code("V0144", "filler_comment");
pub const EFFECT_NOT_ALLOWED: Code = code("V0145", "effect_not_allowed");
pub const BAD_MANIFEST: Code = code("V0146", "bad_manifest");
pub const NO_SPEC: Code = code("V0147", "no_spec");
pub const SPAWN_OUTSIDE_SCOPE: Code = code("V0148", "spawn_outside_scope");
pub const TASK_ESCAPE: Code = code("V0149", "task_escape");
pub const NOT_SHAREABLE: Code = code("V0150", "not_shareable");
pub const BAD_STYLE: Code = code("V0151", "bad_style");
pub const LOW_CONTRAST: Code = code("V0152", "low_contrast");
pub const BAD_VIEW: Code = code("V0153", "bad_view");
pub const NO_ALT: Code = code("V0154", "no_text_alternative");
pub const DUPLICATE_BODY: Code = code("V0155", "duplicate_body");
pub const ONE_USE_WRAPPER: Code = code("V0156", "one_use_wrapper");
pub const LOCK_ORDER: Code = code("V0157", "lock_order");
pub const BAD_UNSAFE: Code = code("V0158", "bad_unsafe");
pub const UNKNOWN_MACRO: Code = code("V0159", "unknown_macro");
pub const BAD_MACRO: Code = code("V0160", "bad_macro");
pub const BAD_FN_VALUE: Code = code("V0161", "bad_function_value");
pub const MISPLACED_ATTRIBUTE: Code = code("V0170", "misplaced_attribute");
pub const BAD_ATTRIBUTE: Code = code("V0171", "bad_attribute");
pub const BAD_TEST_INPUT: Code = code("V0172", "bad_test_input");

pub const NOT_FETCHED: Code = code("V0165", "package_not_fetched");
pub const BAD_LOCK: Code = code("V0166", "bad_lock_file");
pub const COMMIT_CONFLICT: Code = code("V0167", "commit_conflict");
pub const PACKAGE_LEAVES: Code = code("V0168", "package_leaves_folder");

// ---- C libraries ----
pub const BAD_EXTERN: Code = code("V0175", "bad_extern");
pub const BAD_FFI_TYPE: Code = code("V0176", "bad_ffi_type");
pub const BAD_OPAQUE: Code = code("V0177", "bad_opaque_use");
pub const NEEDS_C: Code = code("V0178", "needs_c_target");

// ---- Proofs ----
pub const NOT_PROVED: Code = code("V0300", "not_proved");
pub const PROOF_UNKNOWN: Code = code("V0301", "proof_unknown");
pub const SPEC_TOO_WEAK: Code = code("V0302", "spec_too_weak");
pub const NOT_CERTIFIED: Code = code("V0303", "not_certified");
pub const NEVER_CALLABLE: Code = code("V0304", "never_callable");

// ---- Formatting ----
pub const NOT_FORMATTED: Code = code("V0200", "not_formatted");
