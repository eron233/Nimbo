# Disposable local TLS fixture (tests only)

Generated exclusively for the Nimbo loopback test. The CA private key was
not included. The leaf private key is publicly visible synthetic test data
and is suitable for no other purpose. **Never install this root in Windows,
a system trust store, a user profile or a release.** The test creates a
separate Servo process with only this test CA, normal certificate validation
enabled, and the existing numeric loopback transport restriction.

The leaf has the IP SAN 127.0.0.1, no DNS SAN, serverAuth and normal validity.
The fixture exercises successful TLS with the matching IP and refusal of
the same endpoint when addressed by the wrong DNS hostname. No external
website, real account, real TLS certificate, or production configuration is
used.
