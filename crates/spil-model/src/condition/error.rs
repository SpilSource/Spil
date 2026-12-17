/// Why a map is not a valid condition.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConditionError {
    #[error("condition needs one of `all`, `any`, `not` or `state`")]
    Empty,
    #[error("only one of `all`, `any`, `not` is allowed per condition")]
    MultipleCombinators,
    #[error("`{0}` cannot be combined with `state` or an operator")]
    MixedKeys(&'static str),
    #[error("operator `{0}` needs a `state`")]
    OperatorWithoutState(&'static str),
    #[error("leaf on `{0}` needs exactly one operator (eq, ne, in, gt, lt, gte, lte, exists)")]
    NoOperator(String),
    #[error("leaf on `{state}` has several operators ({operators}); use exactly one")]
    SeveralOperators { state: String, operators: String },
    #[error("`in` needs an array")]
    InNotArray,
    #[error("`{0}` needs a number")]
    NotANumber(&'static str),
    #[error("`exists` needs a boolean")]
    ExistsNotBool,
}
