use crate::test_gateway::TestGateway;

#[tokio::test]
async fn the_folder_is_gone_once_the_gateway_stops() {
    let test_gateway = TestGateway::new().await;
    let path = test_gateway.folder.0.clone();
    let held = path.join("gateway.db").exists();
    drop(test_gateway);
    assert_eq!((held, path.exists()), (true, false));
}

#[tokio::test]
async fn every_resource_is_served() {
    let gateway = TestGateway::new().await.gateway;
    assert!(
        gateway.mail.is_some()
            && gateway.drive.is_some()
            && gateway.calendar.is_some()
            && gateway.contacts.is_some()
    );
}
