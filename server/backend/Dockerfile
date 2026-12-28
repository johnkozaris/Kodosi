FROM --platform=$BUILDPLATFORM mcr.microsoft.com/dotnet/sdk:11.0.101@sha256:d50f6bd1a60bcc7a16eb0ea542e5663a7ddba5308a35f106c53e5c4465873831 AS build
WORKDIR /source
COPY --link Directory.Build.props Directory.Packages.props NuGet.Config ./
COPY --link src/Kodosi.Host/Kodosi.Host.csproj src/Kodosi.Host/packages.lock.json src/Kodosi.Host/
RUN dotnet restore src/Kodosi.Host/Kodosi.Host.csproj --locked-mode
COPY --link src/Kodosi.Host/ src/Kodosi.Host/
RUN dotnet publish src/Kodosi.Host/Kodosi.Host.csproj --configuration Release --no-restore --output /app/publish /p:UseAppHost=false

FROM mcr.microsoft.com/dotnet/aspnet:11.0.1@sha256:7307feb1b08419ff3d001b9f0280fbc090f5ec31f8de3caddac5b460e9e284a9 AS runtime
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends curl && rm -rf /var/lib/apt/lists/*
COPY --link --from=build /app/publish/ ./
USER $APP_UID
EXPOSE 8080 3478/udp
ENTRYPOINT ["dotnet", "Kodosi.Host.dll"]
