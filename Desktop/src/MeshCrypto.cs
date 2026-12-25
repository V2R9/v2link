using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;

namespace V2Link
{
    /// <summary>AES-256-GCM from Windows itself (CNG). .NET Framework has no class for it.</summary>
    sealed unsafe class Aead : IDisposable
    {
        public const int Tag = 16;
        static IntPtr _alg; static readonly object AlgLock = new object();
        IntPtr _key; readonly object _lock = new object();

        public Aead(byte[] key)
        {
            lock (AlgLock)
                if (_alg == IntPtr.Zero)
                {
                    Check(BCryptOpenAlgorithmProvider(out var alg, "AES", null, 0));
                    Check(BCryptSetProperty(alg, "ChainingMode", "ChainingModeGCM", 32, 0));
                    _alg = alg;
                }
            Check(BCryptGenerateSymmetricKey(_alg, out _key, IntPtr.Zero, 0, key, key.Length, 0));
        }

        /// <summary>Writes len + 16 bytes to dst. The same key must never see the same nonce twice.</summary>
        public void Seal(byte* nonce, byte* src, int len, byte* dst)
        {
            var info = Info.New(nonce, dst + len);
            lock (_lock) Check(BCryptEncrypt(_key, src, len, &info, null, 0, dst, len, out _, 0));
        }

        /// <summary>len counts the 16 bytes of the tag. False: the data is damaged or was made with another key.</summary>
        public bool Open(byte* nonce, byte* src, int len, byte* dst)
        {
            if (len < Tag) return false;
            var info = Info.New(nonce, src + len - Tag);
            lock (_lock) return _key != IntPtr.Zero && BCryptDecrypt(_key, src, len - Tag, &info, null, 0, dst, len - Tag, out _, 0) == 0;
        }

        /// <summary>For single messages: a random nonce goes in front.</summary>
        public byte[] Seal(byte[] data)
        {
            var res = new byte[12 + data.Length + Tag]; var n = Rnd.Bytes(12); Buffer.BlockCopy(n, 0, res, 0, 12);
            fixed (byte* r = res) fixed (byte* d = data.Length == 0 ? new byte[1] : data) Seal(r, d, data.Length, r + 12);
            return res;
        }
        public byte[] Open(byte[] data)
        {
            if (data == null || data.Length < 12 + Tag) return null;
            var res = new byte[data.Length - 12 - Tag];
            fixed (byte* d = data) fixed (byte* r = res.Length == 0 ? new byte[1] : res) return Open(d, d + 12, data.Length - 12, r) ? res : null;
        }

        public void Dispose() { lock (_lock) { if (_key != IntPtr.Zero) BCryptDestroyKey(_key); _key = IntPtr.Zero; } }

        static void Check(int status) { if (status != 0) throw new CryptographicException($"Windows encryption error 0x{status:X8}"); }

        [StructLayout(LayoutKind.Sequential)]
        struct Info
        {
            int cbSize, version; byte* nonce; int cbNonce; byte* aad; int cbAad; byte* tag; int cbTag; byte* mac; int cbMac; int cbAAD; long cbData; int flags;
            public static Info New(byte* nonce, byte* tag) => new Info { cbSize = sizeof(Info), version = 1, nonce = nonce, cbNonce = 12, tag = tag, cbTag = Tag };
        }
        [DllImport("bcrypt.dll", CharSet = CharSet.Unicode)] static extern int BCryptOpenAlgorithmProvider(out IntPtr alg, string id, string impl, int flags);
        [DllImport("bcrypt.dll", CharSet = CharSet.Unicode)] static extern int BCryptSetProperty(IntPtr h, string prop, [MarshalAs(UnmanagedType.LPWStr)] string val, int size, int flags);
        [DllImport("bcrypt.dll")] static extern int BCryptGenerateSymmetricKey(IntPtr alg, out IntPtr key, IntPtr obj, int cbObj, byte[] secret, int cb, int flags);
        [DllImport("bcrypt.dll")] static extern int BCryptEncrypt(IntPtr key, byte* src, int len, Info* info, byte* iv, int cbIv, byte* dst, int cb, out int done, int flags);
        [DllImport("bcrypt.dll")] static extern int BCryptDecrypt(IntPtr key, byte* src, int len, Info* info, byte* iv, int cbIv, byte* dst, int cb, out int done, int flags);
        [DllImport("bcrypt.dll")] static extern int BCryptDestroyKey(IntPtr key);
    }

    static class Rnd
    {
        static readonly RandomNumberGenerator R = RandomNumberGenerator.Create();
        public static byte[] Bytes(int n) { var b = new byte[n]; lock (R) R.GetBytes(b); return b; }
        public static int Int(int max) => (int)(BitConverter.ToUInt32(Bytes(4), 0) % (uint)max);
    }

    static class Kdf
    {
        public static byte[] Hmac(byte[] key, params byte[][] data)
        {
            using (var h = new HMACSHA256(key))
            {
                foreach (var d in data) h.TransformBlock(d, 0, d.Length, null, 0);
                h.TransformFinalBlock(new byte[0], 0, 0); return h.Hash;
            }
        }
        /// <summary>One labelled 32-byte key out of a strong secret (the "expand" half of HKDF).</summary>
        public static byte[] Key(byte[] secret, string label) => Hmac(secret, Encoding.UTF8.GetBytes(label), new byte[] { 1 });

        [DllImport("bcrypt.dll", CharSet = CharSet.Unicode)] static extern int BCryptOpenAlgorithmProvider(out IntPtr alg, string id, string impl, int flags);
        [DllImport("bcrypt.dll")] static extern int BCryptCloseAlgorithmProvider(IntPtr alg, int flags);
        [DllImport("bcrypt.dll")] static extern int BCryptDeriveKeyPBKDF2(IntPtr alg, byte[] pass, int cbPass, byte[] salt, int cbSalt, ulong rounds, byte[] key, int cbKey, int flags);

        /// <summary>Network name + password → the secret every member shares. Slow on purpose, against guessing.</summary>
        public static byte[] Password(string name, string password)
        {
            byte[] salt = Encoding.UTF8.GetBytes("v2link-net-1|" + (name ?? "").Trim().ToLowerInvariant()), pass = Encoding.UTF8.GetBytes(password ?? ""), res = new byte[32];
            // Windows' own code: 20 times faster than .NET Framework's, so the password can be made 3 times harder to guess
            int e = BCryptOpenAlgorithmProvider(out var alg, "SHA256", null, 8); if (e == 0) { e = BCryptDeriveKeyPBKDF2(alg, pass, pass.Length, salt, salt.Length, 600_000, res, res.Length, 0); BCryptCloseAlgorithmProvider(alg, 0); }
            if (e != 0) throw new CryptographicException($"Windows encryption error 0x{e:X8}");
            return res;
        }
    }

    /// <summary>An ECDH key pair (P-256). The public half travels as 64 bytes.</summary>
    sealed class KeyPair : IDisposable
    {
        readonly CngKey _key;
        public readonly byte[] Public;
        KeyPair(CngKey key) { _key = key; var b = key.Export(CngKeyBlobFormat.EccPublicBlob); Public = new byte[64]; Buffer.BlockCopy(b, 8, Public, 0, 64); }
        public static KeyPair New() => new KeyPair(CngKey.Create(CngAlgorithm.ECDiffieHellmanP256, null, new CngKeyCreationParameters { ExportPolicy = CngExportPolicies.AllowPlaintextExport }));
        public byte[] Export() => _key.Export(CngKeyBlobFormat.EccPrivateBlob);
        public static KeyPair Import(byte[] blob) => new KeyPair(CngKey.Import(blob, CngKeyBlobFormat.EccPrivateBlob));

        /// <summary>The secret this pair and the other public key have in common.</summary>
        public byte[] Agree(byte[] other)
        {
            var blob = new byte[72]; Buffer.BlockCopy(BitConverter.GetBytes(0x314B4345), 0, blob, 0, 4); Buffer.BlockCopy(BitConverter.GetBytes(32), 0, blob, 4, 4); Buffer.BlockCopy(other, 0, blob, 8, 64);
            using (var o = CngKey.Import(blob, CngKeyBlobFormat.EccPublicBlob)) // refuses a point that is not on the curve
            using (var dh = new ECDiffieHellmanCng(_key) { KeyDerivationFunction = ECDiffieHellmanKeyDerivationFunction.Hash, HashAlgorithm = CngAlgorithm.Sha256 }) return dh.DeriveKeyMaterial(o);
        }
        public void Dispose() => _key.Dispose();

        /// <summary>Who somebody is: a short fingerprint of their permanent public key.</summary>
        public static string IdOf(byte[] pub) { using (var s = SHA256.Create()) return BitConverter.ToString(s.ComputeHash(pub), 0, 8).Replace("-", "").ToLowerInvariant(); }
    }

    /// <summary>
    /// The keys between two members of one network. Both sides work out the same keys from: the network password, both
    /// permanent keys and both one-time keys. So nobody else can read the traffic: not the meeting server, not a relay, and
    /// not another member who knows the password. Old traffic stays safe if a permanent key leaks later.
    /// </summary>
    sealed unsafe class Session : IDisposable
    {
        public const int Head = 12, Overhead = Head + Aead.Tag;
        public readonly uint RxIndex;
        readonly uint _txIndex; readonly ulong _txMask, _rxMask; readonly Aead _tx, _rx;
        long _counter;
        ulong _top; readonly ulong[] _seen = new ulong[32]; readonly object _window = new object(); // 2048 packets may arrive out of order

        public Session(byte[] psk, string me, string peer, KeyPair myStatic, KeyPair myOnce, byte[] peerStatic, byte[] peerOnce)
        {
            bool low = string.CompareOrdinal(me, peer) < 0;
            var lo = low ? myOnce.Public : peerOnce; var hi = low ? peerOnce : myOnce.Public;
            var secret = Kdf.Hmac(psk, myOnce.Agree(peerOnce), myStatic.Agree(peerStatic), lo, hi);
            string up = low ? "low>high" : "high>low", down = low ? "high>low" : "low>high";
            _tx = new Aead(Kdf.Key(secret, up)); _rx = new Aead(Kdf.Key(secret, down));
            var a = Kdf.Key(secret, up + "|head"); var b = Kdf.Key(secret, down + "|head");
            _txIndex = BitConverter.ToUInt32(a, 0); _txMask = BitConverter.ToUInt64(a, 8); RxIndex = BitConverter.ToUInt32(b, 0); _rxMask = BitConverter.ToUInt64(b, 8);
        }

        /// <summary>plain[0..len] → packet. Returns the packet's length.</summary>
        public int Seal(byte[] plain, int len, byte[] packet, int at = 0)
        {
            ulong c = (ulong)System.Threading.Interlocked.Increment(ref _counter);
            byte* nonce = stackalloc byte[12]; *(uint*)nonce = 0; *(ulong*)(nonce + 4) = c;
            fixed (byte* p = plain) fixed (byte* o = &packet[at])
            {
                *(uint*)o = _txIndex; *(ulong*)(o + 4) = c ^ _txMask;
                _tx.Seal(nonce, p, len, o + Head);
            }
            return len + Overhead;
        }

        /// <summary>Returns the length of the plain text, or -1 for a packet that is not genuine or was seen before.</summary>
        public int Open(byte[] packet, int at, int len, byte[] plain)
        {
            if (len < Overhead) return -1;
            ulong c;
            fixed (byte* p = &packet[at]) fixed (byte* o = plain)
            {
                c = *(ulong*)(p + 4) ^ _rxMask;
                lock (_window) if (Old(c)) return -1;
                byte* nonce = stackalloc byte[12]; *(uint*)nonce = 0; *(ulong*)(nonce + 4) = c;
                if (!_rx.Open(nonce, p + Head, len - Head, o)) return -1;
            }
            lock (_window)
            {
                if (Old(c)) return -1;
                if (c > _top)
                {
                    ulong a = _top / 64, b = c / 64;
                    for (ulong i = a + 1; i <= b && i <= a + 32; i++) _seen[i % 32] = 0;
                    _top = c;
                }
                _seen[c / 64 % 32] |= 1UL << (int)(c % 64);
            }
            return len - Overhead;
        }
        bool Old(ulong c) => c == 0 || (c + 1984 <= _top) || (c <= _top && (_seen[c / 64 % 32] & (1UL << (int)(c % 64))) != 0);
        public static uint IndexOf(byte[] packet, int at) => BitConverter.ToUInt32(packet, at);
        public void Dispose() { _tx.Dispose(); _rx.Dispose(); }
    }
}
