using System.Security.Cryptography;
using System.Text.Json;

sealed record CatalogContract(int Version, string Route, string? StockParameter, string DigestHeader)
{
    internal static (CatalogContract Contract, string Digest) Read()
    {
        byte[] bytes = File.ReadAllBytes(Path.Combine(AppContext.BaseDirectory, "contract", "catalog.json"));
        var contract = JsonSerializer.Deserialize<CatalogContract>(bytes, JsonSerializerOptions.Web)
            ?? throw new InvalidDataException("The catalog contract is empty");
        return (contract, Convert.ToHexStringLower(SHA256.HashData(bytes)));
    }
}
