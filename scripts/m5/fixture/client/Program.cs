var (contract, digest) = CatalogContract.Read();
if (args.Length != 1)
    throw new ArgumentException("Usage: Client <base-url>");

using var http = new HttpClient(new HttpClientHandler { UseProxy = false });
using var response = await http.GetAsync(new Uri(new Uri(args[0]), contract.Route));
response.EnsureSuccessStatusCode();
if (!response.Headers.TryGetValues(contract.DigestHeader, out var revisions) || revisions.Single() != digest)
{
    Console.Error.WriteLine("The backend is using a different catalog contract");
    return 2;
}

Console.WriteLine(await response.Content.ReadAsStringAsync());
return 0;
