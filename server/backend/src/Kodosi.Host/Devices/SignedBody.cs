using Kodosi.Security;

namespace Kodosi.Devices;

// A device's certificate or a list of devices as it was sent: the bytes and the signature over them.
internal sealed record SignedBody(byte[] Bytes, byte[] Signature)
{
    public static SignedBody Certificate(string body, string signature) =>
        new(Limits.Base64(body, "Device certificate", IdentityWireFormat.MaxDeviceCertificateBodyLength),
            Limits.Base64(signature, "Certificate signature", IdentityWireFormat.MlDsa65SignatureLength));

    public static SignedBody DeviceList(string body, string signature) =>
        new(Limits.Base64(body, "Signed device list", IdentityWireFormat.MaxSignedDeviceListBodyLength),
            Limits.Base64(signature, "List signature", IdentityWireFormat.MlDsa65SignatureLength));

    public bool Is(byte[] bytes, byte[] signature) =>
        Bytes.AsSpan().SequenceEqual(bytes) && Signature.AsSpan().SequenceEqual(signature);

    public void RequireSignedBy(byte[] key, ReadOnlySpan<byte> domain)
    {
        if (!SignatureVerifier.Verify(key, Proofs.Tagged(domain, Bytes), Signature)) throw ApiException.Forbidden("Invalid identity signature.");
    }
}

// What a request brings when it adds a device: the device's certificate and the list of devices with it.
internal interface IAddsDevice
{
    string DeviceCertificate { get; }
    string DeviceCertificateSignature { get; }
    string SignedDeviceList { get; }
    string SignedDeviceListSignature { get; }
}
