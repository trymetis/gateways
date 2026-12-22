use metis_gateway_db::Value;

use super::{params, references};

#[test]
fn a_bound_value_never_shows_when_the_parameters_are_printed() {
    let values = [
        Value::Text("odile-secret".to_owned()),
        Value::Blob(vec![201, 202]),
        Value::Integer(7_654_321),
    ];
    let printed = format!("{:?}", references(&params(&values)));
    assert_eq!(printed, "[Param, Param, Param]");
}
