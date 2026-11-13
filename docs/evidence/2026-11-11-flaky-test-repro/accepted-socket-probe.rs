// macOS probe: accepted sockets inherit the nonblocking listener flag.
use std::{io::{Read, Write}, net::{TcpListener, TcpStream}, time::{Duration, Instant}};
fn main() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let (mut server, _) = loop { match listener.accept() {
        Ok(stream) => break stream,
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(1)),
        Err(error) => panic!("accept failed: {error}"),
    }};
    server.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    let start = Instant::now();
    let error = server.read(&mut [0]).unwrap_err();
    let elapsed = start.elapsed();
    println!("accepted_read_error={:?} elapsed_ms={:.3}", error.kind(), elapsed.as_secs_f64()*1000.0);
    assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
    assert!(elapsed < Duration::from_millis(100));
    server.set_nonblocking(false).unwrap();
    let writer = std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(30)); client.write_all(b"x").unwrap(); });
    let mut byte = [0];
    assert_eq!(server.read(&mut byte).unwrap(), 1);
    assert_eq!(byte, *b"x");
    writer.join().unwrap();
    println!("blocking_read_received_delayed_byte=true");
}
