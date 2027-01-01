//! Apple's SRP logins to a Mac, RFB security types 33 and 36: the macOS account's
//! password proved without being sent, as Apple's own viewer logs in.
//!
//! A Mac lists 36 unless its network directory nodes and a preference forbid SRP,
//! and 33 always. Of 33, the SRP form is taken only from a Mac that also lists
//! 36; both forms run the same four SRP messages, 33 with the first of them
//! encrypted to the Mac's RSA key, which keeps the account name off the wire.
//! That is the order Apple's viewer chooses in, and [`crate::vnc`] follows it,
//! falling back to type 30's Diffie-Hellman login only where neither is listed.
//! See docs/apple-vnc-889.md, "Other login types".
//!
//! ## The SRP
//!
//! SRP-6a over RFC 5054's 4096-bit group with SHA-512. The password is stretched
//! first, and the identity inside `x` and the client's proof is empty:
//!
//! ```text
//! x  = H(salt || H(":" || PBKDF2-HMAC-SHA512(password, salt, iterations, 128)))
//! k  = H(N || g)          u  = H(A || B)          K  = H(S)
//! M1 = H(H(N) ^ H(g) || H("") || salt || A || B || K)
//! M2 = H(A || M1 || K)
//! ```
//!
//! with every number padded to the length of `N`. `M2` proves the Mac holds the
//! password's verifier, so a login that completes has authenticated the Mac too,
//! which type 30 never did. What Apple's SASL-like options name (ChaCha20-Poly1305
//! protection) plays no part: the record layer above is keyed as after type 30,
//! its rekey wrapped under the first 16 bytes of `SHA-256(K)`.
//!
//! ## The messages
//!
//! Each is a `u32` length and a buffer that repeats it, then fields: `u8`s, big
//! numbers and strings behind a `u16` length, opaque values behind a `u8` one, a
//! `u64` iteration count and a `u32` buffer size.
//!
//! ```text
//! viewer → Mac   s("") s(account) s("") o("")
//! Mac → viewer   u8(0) N g o(salt) B u64(iterations) s(options)
//! viewer → Mac   A o(M1) s(options) o(16 random bytes)
//! Mac → viewer   o(M2) o(16 bytes) s("") u32(0)
//! ```
//!
//! The account goes in the second string: in the first, the Mac answers as for an
//! account it does not have, with a made-up salt, and refuses the proof. The
//! options go back as the Mac sent them; without `replay_detection` it refuses
//! the login even after the proof checks out.
//!
//! Type 36 sends these as they are. Type 33 first asks for the Mac's RSA key
//! (kind 0), then sends the first message under it with PKCS#1 v1.5 and the
//! third in clear, each in an `RSA1` envelope of kind 2; the Mac answers each
//! with its step, 2, and the message behind a `u16` length.
//!
//! ## A refusal
//!
//! A Mac that refuses the proof sends no fourth message. Over 36 the next word is
//! SecurityResult 1 itself; over 33 an empty step-2 answer comes first. Either way
//! the Mac has held it back by its failure delay, and it counts one wrong password
//! as two failed logins towards the lockout that follows eight.

use anyhow::Context as _;
use log::debug;
use num_bigint::BigUint;
use rand::Rng as _;
use rsa::pkcs8::DecodePublicKey as _;
use rsa::traits::PublicKeyParts as _;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use sha2::{Digest as _, Sha256, Sha512};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

/// Apple's RSA login, whose kind 2 carries the SRP.
pub(crate) const SECURITY_RSA: u8 = 33;
/// The SRP in clear.
pub(crate) const SECURITY_SRP: u8 = 36;

/// Which of the two types carries the SRP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Carrier {
    /// Type 33: the first message under the Mac's RSA key.
    Rsa,
    /// Type 36: every message in clear.
    Clear,
}

impl Carrier {
    pub(crate) fn security_type(self) -> u8 {
        match self {
            Carrier::Rsa => SECURITY_RSA,
            Carrier::Clear => SECURITY_SRP,
        }
    }
}

/// RFC 5054's 4096-bit group, the one macOS 26 offers, with generator 5.
const GROUP_4096: &str = "\
    FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74\
    020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F1437\
    4FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED\
    EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3DC2007CB8A163BF05\
    98DA48361C55D39A69163FA8FD24CF5F83655D23DCA3AD961C62F356208552BB\
    9ED529077096966D670C354E4ABC9804F1746C08CA18217C32905E462E36CE3B\
    E39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9DE2BCBF695581718\
    3995497CEA956AE515D2261898FA051015728E5A8AAAC42DAD33170D04507A33\
    A85521ABDF1CBA64ECFB850458DBEF0A8AEA71575D060C7DB3970F85A6E1E4C7\
    ABF5AE8CDB0933D71E8C94E04A25619DCEE3D2261AD2EE6BF12FFA06D98A0864\
    D87602733EC86A64521F2B18177B200CBBE117577A615D6C770988C0BAD946E2\
    08E24FA074E5AB3143DB5BFCE0FD108E4B82D120A92108011A723C12A787E6D7\
    88719A10BDBA5B2699C327186AF4E23C1A946834B6150BDA2583E9CA2AD44CE8\
    DBBBC2DB04DE8EF92E8EFC141FBECAA6287C59474E6BC05D99B2964FA090C3A2\
    233BA186515BE7ED1F612970CEE2D7AFB81BDD762170481CD0069127D5B05AA9\
    93B4EA988D8FDDC186FFB7DC90A6C08F4DF435C934063199FFFFFFFFFFFFFFFF";
const GENERATOR: u8 = 5;

/// The longest message read: the Mac's challenge is 1163 bytes, its RSA key 301.
const MAX_MESSAGE: u32 = 0x8000;
/// The most PBKDF2 iterations worked through for a Mac. macOS 26 asked 125,000
/// for an account, and made up 19,417 for one it did not have.
const MAX_ITERATIONS: u64 = 1_000_000;
/// The RSA key sizes a Mac's is taken at, in bits; macOS 26 sends 2048.
const RSA_BITS: std::ops::RangeInclusive<usize> = 2048..=4096;
/// `RSA1` envelopes of kind 2 are padded to these sizes, as they were sent to
/// the Mac when it was measured: the first message's and the proof's.
const ENVELOPE_HELLO: usize = 650;
const ENVELOPE_PROOF: usize = 1076;
const ENVELOPE: [u8; 6] = [0x01, 0x00, b'R', b'S', b'A', b'1'];
const KIND_KEY: [u8; 4] = [0, 0, 0, 0];
const KIND_SRP: [u8; 2] = [0, 2];
/// The Mac's step on every kind-2 answer.
const STEP_SRP: u32 = 2;

/// The refusal both Apple logins end in: the result word alone, since a Mac sends
/// its reason only to an RFB 3.8 viewer.
pub(crate) fn refused(result: u32) -> anyhow::Error {
    anyhow::anyhow!("VNC authentication failed: the Mac refused the login (result {result})")
}

/// Log in as `username`, the security type's byte included: the Mac reads it with
/// the first message. Returns the key the record layer's rekey is wrapped under,
/// with the SecurityResult still to read.
pub(crate) async fn authenticate<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    reader: &mut R,
    writer: &mut W,
    carrier: Carrier,
    username: &str,
    password: &str,
) -> anyhow::Result<[u8; 16]> {
    let hello = hello(username)?;
    let selector = [carrier.security_type()];
    let challenge = match carrier {
        Carrier::Clear => {
            writer
                .write_all(&[&selector[..], &framed(&hello)].concat())
                .await?;
            Challenge::parse(&read_message(reader).await?)?
        }
        Carrier::Rsa => {
            let ask = framed(&[&ENVELOPE[..], &KIND_KEY].concat());
            writer.write_all(&[&selector[..], &ask].concat()).await?;
            let key = read_rsa_key(&read_message(reader).await?)?;
            let sealed = key
                .encrypt(&mut rand::rng(), Pkcs1v15Encrypt, &hello)
                .context("encrypting the SRP login to the Mac's RSA key")?;
            writer
                .write_all(&framed(&envelope(&sealed, ENVELOPE_HELLO)?))
                .await?;
            let answer = read_message(reader).await?;
            Challenge::parse(srp_answer(&answer).context("reading the Mac's SRP challenge")?)?
        }
    };
    debug!(
        "vnc: Apple SRP login ({carrier:?}) as {username:?}, {} iterations",
        challenge.iterations
    );

    let mut private = [0u8; 64];
    rand::rng().fill_bytes(&mut private);
    let proof = {
        let (challenge, password) = (challenge.clone(), password.to_owned());
        // PBKDF2 and three 4096-bit exponentiations: a tenth of a second or so,
        // which is not a thing to do on the runtime's own threads.
        tokio::task::spawn_blocking(move || Proof::new(&challenge, &password, &private))
            .await
            .context("the SRP proof's task failed")??
    };
    let evidence = evidence(&proof, &challenge.options)?;
    match carrier {
        Carrier::Clear => {
            writer.write_all(&framed(&evidence)).await?;
            // No fourth message on a refusal: this word is the SecurityResult.
            let len = reader.read_u32().await?;
            if len <= 1 {
                return Err(refused(len));
            }
            let confirmation = read_body(reader, len).await?;
            proof.check(&confirmation)?;
        }
        Carrier::Rsa => {
            writer
                .write_all(&framed(&envelope(&evidence, ENVELOPE_PROOF)?))
                .await?;
            let answer = read_message(reader).await?;
            let confirmation = srp_answer(&answer).context("reading the Mac's SRP answer")?;
            if confirmation.is_empty() {
                return Err(refused(reader.read_u32().await?));
            }
            proof.check(confirmation)?;
        }
    }
    Ok(proof.wrap_key())
}

/// The first message: the account in the second of three strings.
fn hello(username: &str) -> anyhow::Result<Vec<u8>> {
    let mut fields = Vec::new();
    put_string(&mut fields, b"")?;
    put_string(&mut fields, username.as_bytes()).context("the account name")?;
    put_string(&mut fields, b"")?;
    put_opaque(&mut fields, b"")?;
    Ok(framed(&fields))
}

/// The third message: A, the proof, the Mac's own options, and 16 random bytes.
fn evidence(proof: &Proof, options: &str) -> anyhow::Result<Vec<u8>> {
    let mut iv = [0u8; 16];
    rand::rng().fill_bytes(&mut iv);
    let mut fields = Vec::new();
    put_string(&mut fields, &proof.public)?;
    put_opaque(&mut fields, &proof.m1)?;
    put_string(&mut fields, options.as_bytes())?;
    put_opaque(&mut fields, &iv)?;
    Ok(framed(&fields))
}

/// A `u32` length, then the bytes: an SRP buffer around its fields, and a
/// message on the wire around its buffer.
fn framed(bytes: &[u8]) -> Vec<u8> {
    let len = u32::try_from(bytes.len()).expect("an SRP message is far below 4 GiB");
    [&len.to_be_bytes()[..], bytes].concat()
}

/// An `RSA1` envelope of kind 2 around `body`, behind a `u16` length and padded
/// with zeros to `size`.
fn envelope(body: &[u8], size: usize) -> anyhow::Result<Vec<u8>> {
    let len = u16::try_from(body.len()).context("an SRP message too long for its envelope")?;
    let mut out = [&ENVELOPE[..], &KIND_SRP, &len.to_be_bytes(), body].concat();
    anyhow::ensure!(
        out.len() <= size,
        "an SRP message of {} bytes does not fit the {size}-byte envelope",
        body.len()
    );
    out.resize(size, 0);
    Ok(out)
}

fn put_string(out: &mut Vec<u8>, value: &[u8]) -> anyhow::Result<()> {
    let len = u16::try_from(value.len()).context("a value too long for an SRP field")?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(value);
    Ok(())
}

fn put_opaque(out: &mut Vec<u8>, value: &[u8]) -> anyhow::Result<()> {
    let len = u8::try_from(value.len()).context("a value too long for an opaque SRP field")?;
    out.push(len);
    out.extend_from_slice(value);
    Ok(())
}

async fn read_message<R: AsyncRead + Unpin>(reader: &mut R) -> anyhow::Result<Vec<u8>> {
    let len = reader.read_u32().await?;
    read_body(reader, len).await
}

async fn read_body<R: AsyncRead + Unpin>(reader: &mut R, len: u32) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(
        len <= MAX_MESSAGE,
        "the Mac sent a {len}-byte login message, past the {MAX_MESSAGE} bytes one is read as"
    );
    let mut body = vec![0u8; len as usize];
    reader.read_exact(&mut body).await?;
    Ok(body)
}

/// The Mac's answer to kind 0: a `u16` version, a `u32` length, the key as DER,
/// and a zero byte.
fn read_rsa_key(answer: &[u8]) -> anyhow::Result<RsaPublicKey> {
    let mut fields = Fields(answer);
    let _version = fields.u16()?;
    let len = fields.u32()?;
    let der = fields.take(usize::try_from(len)?)?;
    let key = RsaPublicKey::from_public_key_der(der).context("reading the Mac's RSA key")?;
    let bits = key.size() * 8;
    anyhow::ensure!(
        RSA_BITS.contains(&bits),
        "the Mac sent a {bits}-bit RSA key, outside the {}..={} bits taken",
        RSA_BITS.start(),
        RSA_BITS.end()
    );
    Ok(key)
}

/// The SRP buffer of a kind-2 answer: step 2, then a `u16` length and the buffer.
/// Empty where the Mac refused.
fn srp_answer(answer: &[u8]) -> anyhow::Result<&[u8]> {
    let mut fields = Fields(answer);
    let step = fields.u32()?;
    anyhow::ensure!(
        step == STEP_SRP,
        "the Mac answered with step {step}, not {STEP_SRP}"
    );
    let len = fields.u16()?;
    let body = fields.take(usize::from(len))?;
    fields.end()?;
    Ok(body)
}

/// An SRP buffer's fields, behind the `u32` length that repeats the message's.
fn unbuffer(buffer: &[u8]) -> anyhow::Result<Fields<'_>> {
    let mut fields = Fields(buffer);
    let len = fields.u32()?;
    anyhow::ensure!(
        usize::try_from(len)? == fields.0.len(),
        "an SRP buffer says {len} bytes and holds {}",
        fields.0.len()
    );
    Ok(fields)
}

struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take(&mut self, n: usize) -> anyhow::Result<&'a [u8]> {
        anyhow::ensure!(n <= self.0.len(), "the Mac's login message ends early");
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }
    fn array<const N: usize>(&mut self) -> anyhow::Result<[u8; N]> {
        Ok(self.take(N)?.try_into().expect("N bytes"))
    }
    fn u8(&mut self) -> anyhow::Result<u8> {
        Ok(self.array::<1>()?[0])
    }
    fn u16(&mut self) -> anyhow::Result<u16> {
        Ok(u16::from_be_bytes(self.array()?))
    }
    fn u32(&mut self) -> anyhow::Result<u32> {
        Ok(u32::from_be_bytes(self.array()?))
    }
    fn u64(&mut self) -> anyhow::Result<u64> {
        Ok(u64::from_be_bytes(self.array()?))
    }
    fn string(&mut self) -> anyhow::Result<&'a [u8]> {
        let len = self.u16()?;
        self.take(usize::from(len))
    }
    fn opaque(&mut self) -> anyhow::Result<&'a [u8]> {
        let len = self.u8()?;
        self.take(usize::from(len))
    }
    fn end(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.0.is_empty(),
            "{} bytes after the end of the Mac's login message",
            self.0.len()
        );
        Ok(())
    }
}

/// The Mac's challenge, the second message.
#[derive(Clone, Debug)]
struct Challenge {
    salt: Vec<u8>,
    server_public: Vec<u8>,
    iterations: u32,
    options: String,
}

impl Challenge {
    fn parse(buffer: &[u8]) -> anyhow::Result<Self> {
        let mut fields = unbuffer(buffer)?;
        let _step = fields.u8()?;
        let prime = fields.string()?;
        let generator = fields.string()?;
        let salt = fields.opaque()?.to_vec();
        let server_public = fields.string()?.to_vec();
        let iterations = fields.u64()?;
        let options = String::from_utf8(fields.string()?.to_vec())
            .context("the Mac's SRP options are not UTF-8")?;
        fields.end()?;
        // Only the group the Mac was measured with: SRP's proof is only as strong
        // as the group it is computed in, and the Mac is not the one to choose it.
        anyhow::ensure!(
            BigUint::from_bytes_be(prime) == group()
                && BigUint::from_bytes_be(generator) == GENERATOR.into(),
            "the Mac offered an SRP group other than RFC 5054's 4096-bit one ({} bits, generator {})",
            prime.len() * 8,
            BigUint::from_bytes_be(generator)
        );
        anyhow::ensure!(
            (1..=MAX_ITERATIONS).contains(&iterations),
            "the Mac asked for {iterations} PBKDF2 iterations, outside the 1..={MAX_ITERATIONS} worked through"
        );
        // B ≡ 0 would fix the session key whatever the password.
        anyhow::ensure!(
            BigUint::from_bytes_be(&server_public) % group() != BigUint::ZERO,
            "the Mac sent a degenerate SRP public key"
        );
        Ok(Self {
            salt,
            server_public,
            iterations: u32::try_from(iterations).expect("bounded above"),
            options,
        })
    }
}

fn group() -> BigUint {
    BigUint::parse_bytes(GROUP_4096.as_bytes(), 16).expect("RFC 5054's prime")
}

fn sha512(parts: &[&[u8]]) -> [u8; 64] {
    let mut hash = Sha512::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().into()
}

/// This side of the exchange: its public value and proof, and what the Mac's
/// proof has to be.
struct Proof {
    public: Vec<u8>,
    m1: [u8; 64],
    m2: [u8; 64],
    session: [u8; 64],
}

impl Proof {
    fn new(challenge: &Challenge, password: &str, private: &[u8]) -> anyhow::Result<Self> {
        let n = group();
        let g = BigUint::from(GENERATOR);
        let width = n.to_bytes_be().len();
        let pad = |value: &BigUint| {
            let bytes = value.to_bytes_be();
            let mut out = vec![0u8; width - bytes.len()];
            out.extend_from_slice(&bytes);
            out
        };
        let (pn, pg) = (pad(&n), pad(&g));
        let b = BigUint::from_bytes_be(&challenge.server_public);
        let pb = pad(&b);

        let mut stretched = [0u8; 128];
        pbkdf2::pbkdf2_hmac::<Sha512>(
            password.as_bytes(),
            &challenge.salt,
            challenge.iterations,
            &mut stretched,
        );
        let x = BigUint::from_bytes_be(&sha512(&[&challenge.salt, &sha512(&[b":", &stretched])]));

        let a = BigUint::from_bytes_be(private);
        let public = g.modpow(&a, &n);
        let pa = pad(&public);
        let k = BigUint::from_bytes_be(&sha512(&[&pn, &pg]));
        let u = BigUint::from_bytes_be(&sha512(&[&pa, &pb]));
        anyhow::ensure!(u != BigUint::ZERO, "the SRP scrambler came out zero");
        let base = (&b + &n - (k * g.modpow(&x, &n)) % &n) % &n;
        let secret = base.modpow(&(a + u * x), &n);
        let session = sha512(&[&pad(&secret)]);

        let mut mixed = sha512(&[&pn]);
        for (m, g) in mixed.iter_mut().zip(sha512(&[&pg])) {
            *m ^= g;
        }
        let m1 = sha512(&[&mixed, &sha512(&[b""]), &challenge.salt, &pa, &pb, &session]);
        let m2 = sha512(&[&pa, &m1, &session]);
        Ok(Self {
            public: pa,
            m1,
            m2,
            session,
        })
    }

    /// The Mac's fourth message, whose proof has to be the one it owes.
    fn check(&self, buffer: &[u8]) -> anyhow::Result<()> {
        let mut fields = unbuffer(buffer)?;
        let proof = fields.opaque()?;
        let _iv = fields.opaque()?;
        let _options = fields.string()?;
        let _buffer_size = fields.u32()?;
        fields.end()?;
        anyhow::ensure!(
            proof == self.m2,
            "the Mac's SRP proof does not match: whoever answered does not hold this \
             account's password"
        );
        Ok(())
    }

    /// The key the record layer's rekey is wrapped under.
    fn wrap_key(&self) -> [u8; 16] {
        Sha256::digest(self.session)[..16]
            .try_into()
            .expect("16 bytes")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsa::RsaPrivateKey;
    use rsa::pkcs8::{DecodePrivateKey as _, EncodePublicKey as _};
    use tokio::io::DuplexStream;

    /// A fixed key for the scripted Mac: drawing a 2048-bit one per test would
    /// take longer than the tests.
    const MAC_KEY: &[u8] = include_bytes!("../tests/fixtures/mac-rsa-2048.der");
    const ACCOUNT: &str = "andrew";
    const PASSWORD: &str = "correct horse";
    const OPTIONS: &str =
        "mda=SHA-512,replay_detection,conf+int=ChaCha20-Poly1305,kdf=SALTED-SHA512-PBKDF2";
    /// Few, so the tests stay quick; the Mac asks 125,000.
    const ITERATIONS: u64 = 16;
    const SALT: [u8; 32] = [0x5a; 32];

    fn h(parts: &[&[u8]]) -> Vec<u8> {
        let mut hash = Sha512::new();
        for part in parts {
            hash.update(part);
        }
        hash.finalize().to_vec()
    }

    fn padded(value: &BigUint) -> Vec<u8> {
        let bytes = value.to_bytes_be();
        [vec![0u8; 512 - bytes.len()], bytes].concat()
    }

    /// What the Mac does with an answer: everything but `Accept` is a way of
    /// going wrong.
    #[derive(Clone, Copy, PartialEq)]
    enum Mac {
        Accept,
        /// Answer with a proof for some other session key.
        ForgeProof,
    }

    /// The Mac's half, from the server's equations of SRP-6a rather than this
    /// module's client ones: the verifier from the password, `B = kv + g^b`, and
    /// `S = (A·v^u)^b`. A client that reaches the same `S` by its own route has
    /// the arithmetic right. Returns the key the Mac would wrap its rekey under,
    /// or `None` for a refused login.
    async fn serve(mut mac: DuplexStream, carrier: Carrier, how: Mac) -> Option<[u8; 16]> {
        let n = group();
        let g = BigUint::from(GENERATOR);
        let key = RsaPrivateKey::from_pkcs8_der(MAC_KEY).unwrap();

        let mut chosen = [0u8];
        mac.read_exact(&mut chosen).await.unwrap();
        assert_eq!(chosen[0], carrier.security_type());
        let hello = match carrier {
            Carrier::Clear => read_message(&mut mac).await.unwrap(),
            Carrier::Rsa => {
                let ask = read_message(&mut mac).await.unwrap();
                assert_eq!(
                    ask,
                    [&ENVELOPE[..], &KIND_KEY].concat(),
                    "kind 0 asks for the key"
                );
                let der = key.to_public_key().to_public_key_der().unwrap();
                let der = der.as_bytes();
                let answer = [
                    &1u16.to_be_bytes()[..],
                    &u32::try_from(der.len()).unwrap().to_be_bytes(),
                    der,
                    &[0],
                ]
                .concat();
                mac.write_all(&framed(&answer)).await.unwrap();
                let sealed = read_message(&mut mac).await.unwrap();
                assert_eq!(sealed.len(), ENVELOPE_HELLO);
                assert_eq!(sealed[..8], [&ENVELOPE[..], &KIND_SRP].concat());
                let len = usize::from(u16::from_be_bytes([sealed[8], sealed[9]]));
                assert!(sealed[10 + len..].iter().all(|&b| b == 0), "zero padding");
                key.decrypt(Pkcs1v15Encrypt, &sealed[10..10 + len]).unwrap()
            }
        };
        let mut fields = unbuffer(&hello).unwrap();
        let names = [
            fields.string().unwrap(),
            fields.string().unwrap(),
            fields.string().unwrap(),
        ];
        assert_eq!(
            names,
            [&b""[..], ACCOUNT.as_bytes(), b""],
            "the account is the second string"
        );
        assert_eq!(fields.opaque().unwrap(), b"");
        fields.end().unwrap();

        // The verifier, as the Mac keeps it for the account's password.
        let mut stretched = [0u8; 128];
        pbkdf2::pbkdf2_hmac::<Sha512>(
            PASSWORD.as_bytes(),
            &SALT,
            ITERATIONS as u32,
            &mut stretched,
        );
        let x = BigUint::from_bytes_be(&h(&[&SALT, &h(&[b":", &stretched])]));
        let v = g.modpow(&x, &n);
        let b = BigUint::from_bytes_be(&[0x3c; 64]);
        let k = BigUint::from_bytes_be(&h(&[&padded(&n), &padded(&g)]));
        let server_public = (k * &v + g.modpow(&b, &n)) % &n;

        let mut challenge = vec![0u8];
        put_string(&mut challenge, &n.to_bytes_be()).unwrap();
        put_string(&mut challenge, &g.to_bytes_be()).unwrap();
        put_opaque(&mut challenge, &SALT).unwrap();
        put_string(&mut challenge, &padded(&server_public)).unwrap();
        challenge.extend_from_slice(&ITERATIONS.to_be_bytes());
        put_string(&mut challenge, OPTIONS.as_bytes()).unwrap();
        let challenge = framed(&challenge);
        let on_step = |buffer: &[u8]| {
            [
                &STEP_SRP.to_be_bytes()[..],
                &u16::try_from(buffer.len()).unwrap().to_be_bytes(),
                buffer,
            ]
            .concat()
        };
        match carrier {
            Carrier::Clear => mac.write_all(&framed(&challenge)).await.unwrap(),
            Carrier::Rsa => mac.write_all(&framed(&on_step(&challenge))).await.unwrap(),
        }

        let evidence = read_message(&mut mac).await.unwrap();
        let evidence = match carrier {
            Carrier::Clear => evidence,
            Carrier::Rsa => {
                assert_eq!(evidence.len(), ENVELOPE_PROOF);
                assert_eq!(evidence[..8], [&ENVELOPE[..], &KIND_SRP].concat());
                let len = usize::from(u16::from_be_bytes([evidence[8], evidence[9]]));
                evidence[10..10 + len].to_vec()
            }
        };
        let mut fields = unbuffer(&evidence).unwrap();
        let client_public = fields.string().unwrap().to_vec();
        let m1 = fields.opaque().unwrap().to_vec();
        assert_eq!(
            fields.string().unwrap(),
            OPTIONS.as_bytes(),
            "the Mac's options go back"
        );
        assert_eq!(fields.opaque().unwrap().len(), 16);
        fields.end().unwrap();

        let a = BigUint::from_bytes_be(&client_public);
        let u = BigUint::from_bytes_be(&h(&[&padded(&a), &padded(&server_public)]));
        let secret = (a * v.modpow(&u, &n)).modpow(&b, &n);
        let session = h(&[&padded(&secret)]);
        let hn = h(&[&padded(&n)]);
        let hg = h(&[&padded(&g)]);
        let mixed: Vec<u8> = hn.iter().zip(&hg).map(|(p, q)| p ^ q).collect();
        let expected = h(&[
            &mixed,
            &h(&[b""]),
            &SALT,
            &client_public,
            &padded(&server_public),
            &session,
        ]);
        if m1 != expected {
            match carrier {
                Carrier::Clear => mac.write_all(&1u32.to_be_bytes()).await.unwrap(),
                Carrier::Rsa => {
                    mac.write_all(&framed(&on_step(&[]))).await.unwrap();
                    mac.write_all(&1u32.to_be_bytes()).await.unwrap();
                }
            }
            return None;
        }
        let m2 = match how {
            Mac::Accept => h(&[&client_public, &m1, &session]),
            Mac::ForgeProof => h(&[&client_public, &m1, &[0u8; 64]]),
        };
        let mut confirmation = Vec::new();
        put_opaque(&mut confirmation, &m2).unwrap();
        put_opaque(&mut confirmation, &[7u8; 16]).unwrap();
        put_string(&mut confirmation, b"").unwrap();
        confirmation.extend_from_slice(&0u32.to_be_bytes());
        let confirmation = framed(&confirmation);
        match carrier {
            Carrier::Clear => mac.write_all(&framed(&confirmation)).await.unwrap(),
            Carrier::Rsa => mac
                .write_all(&framed(&on_step(&confirmation)))
                .await
                .unwrap(),
        }
        Some(Sha256::digest(&session)[..16].try_into().unwrap())
    }

    async fn log_in(
        carrier: Carrier,
        password: &str,
        how: Mac,
    ) -> (anyhow::Result<[u8; 16]>, Option<[u8; 16]>) {
        let (client, mac) = tokio::io::duplex(1 << 16);
        let server = tokio::spawn(serve(mac, carrier, how));
        let (mut reader, mut writer) = tokio::io::split(client);
        let result = authenticate(&mut reader, &mut writer, carrier, ACCOUNT, password).await;
        (result, server.await.unwrap())
    }

    /// Both forms log in, and the key each side wraps the rekey under is the same.
    #[tokio::test]
    async fn both_forms_reach_the_macs_session_key() {
        for carrier in [Carrier::Clear, Carrier::Rsa] {
            let (client, mac) = log_in(carrier, PASSWORD, Mac::Accept).await;
            assert_eq!(client.unwrap(), mac.unwrap(), "{carrier:?}");
        }
    }

    /// A wrong password is the Mac's refusal, in the form each type sends it.
    #[tokio::test]
    async fn a_wrong_password_is_refused() {
        for carrier in [Carrier::Clear, Carrier::Rsa] {
            let (client, mac) = log_in(carrier, "wrong", Mac::Accept).await;
            assert!(mac.is_none());
            let err = format!("{:#}", client.unwrap_err());
            assert!(
                err.contains("refused the login (result 1)"),
                "{carrier:?}: {err}"
            );
        }
    }

    /// A Mac that cannot prove it holds the password's verifier is not logged in
    /// to, whatever it says next.
    #[tokio::test]
    async fn a_mac_without_the_verifier_is_not_trusted() {
        let (client, _) = log_in(Carrier::Clear, PASSWORD, Mac::ForgeProof).await;
        let err = format!("{:#}", client.unwrap_err());
        assert!(err.contains("proof does not match"), "{err}");
    }

    fn challenge_with(prime: &[u8], generator: u8, public: &[u8], iterations: u64) -> Vec<u8> {
        let mut fields = vec![0u8];
        put_string(&mut fields, prime).unwrap();
        put_string(&mut fields, &[generator]).unwrap();
        put_opaque(&mut fields, &SALT).unwrap();
        put_string(&mut fields, public).unwrap();
        fields.extend_from_slice(&iterations.to_be_bytes());
        put_string(&mut fields, OPTIONS.as_bytes()).unwrap();
        framed(&fields)
    }

    /// The Mac does not get to choose a weaker group, an endless stretch or a
    /// public key that fixes the session key.
    #[test]
    fn a_challenge_outside_what_the_mac_was_measured_with_is_refused() {
        let n = group().to_bytes_be();
        let sound = Challenge::parse(&challenge_with(&n, GENERATOR, &[2], ITERATIONS)).unwrap();
        assert_eq!(sound.options, OPTIONS);

        let cases = [
            (
                challenge_with(&n[..256], GENERATOR, &[2], ITERATIONS),
                "SRP group",
            ),
            (challenge_with(&n, 2, &[2], ITERATIONS), "SRP group"),
            (
                challenge_with(&n, GENERATOR, &[2], MAX_ITERATIONS + 1),
                "PBKDF2 iterations",
            ),
            (challenge_with(&n, GENERATOR, &[2], 0), "PBKDF2 iterations"),
            (
                challenge_with(&n, GENERATOR, &[0], ITERATIONS),
                "degenerate",
            ),
            (challenge_with(&n, GENERATOR, &n, ITERATIONS), "degenerate"),
        ];
        for (bytes, expected) in cases {
            let err = format!("{:#}", Challenge::parse(&bytes).unwrap_err());
            assert!(err.contains(expected), "{err}");
        }
        let mut trailing = challenge_with(&n, GENERATOR, &[2], ITERATIONS);
        trailing.push(0);
        assert!(
            Challenge::parse(&trailing).is_err(),
            "a buffer that says less than it holds"
        );
    }

    /// The first message, byte for byte as the Mac took it.
    #[test]
    fn the_first_message_names_the_account_second() {
        assert_eq!(
            hello("ab").unwrap(),
            [0, 0, 0, 9, 0, 0, 0, 2, b'a', b'b', 0, 0, 0]
        );
    }
}
