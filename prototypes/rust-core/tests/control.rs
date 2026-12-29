//! tokio alone, without the prototype: does the race checker report the same thing? See README.md.
use tokio::{net::TcpListener, runtime::Builder};
#[test]
fn a_socket_registered_from_another_thread() {
    let io = Builder::new_current_thread().enable_all().build().unwrap();
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.set_nonblocking(true).unwrap();
    let (addr, handle) = (l.local_addr().unwrap(), io.handle().clone());
    std::thread::spawn(move || io.block_on(std::future::pending::<()>()));
    let _tokio = handle.enter();
    let l = TcpListener::from_std(l).unwrap();
    let _client = std::net::TcpStream::connect(addr).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    drop(l);
}
