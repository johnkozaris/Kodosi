using Microsoft.EntityFrameworkCore.Migrations;

#nullable disable

namespace Kodosi.Data.Migrations;

/// <inheritdoc />
public partial class _20261219173148_RetireDosiFromReplacedIdentities : Migration
{
    /// <inheritdoc />
    protected override void Up(MigrationBuilder migrationBuilder)
    {
        // Early resets left Dosi behind. A revoked signer alone is not evidence of a reset:
        // the owner's other devices can still descend from the same first device.
        migrationBuilder.Sql("""
            WITH RECURSIVE roots AS (
                SELECT "UserId", "Id", "Id" AS root
                FROM devices WHERE "Id" = "SignerDeviceId"
                UNION ALL
                SELECT d."UserId", d."Id", parent.root
                FROM devices d
                JOIN roots parent ON parent."UserId" = d."UserId" AND parent."Id" = d."SignerDeviceId"
                WHERE d."Id" <> d."SignerDeviceId"
            ), current_identity AS (
                SELECT d."UserId", min(r.root) AS root
                FROM devices d LEFT JOIN roots r ON r."Id" = d."Id"
                WHERE NOT d."Revoked"
                GROUP BY d."UserId"
                HAVING count(r.root) = count(*) AND count(DISTINCT r.root) = 1
            )
            DELETE FROM projects p
            USING project_key_states k, roots signer, current_identity owner
            WHERE p."Dosi" AND k."ProjectId" = p."Id" AND k."Version" = 1
              AND owner."UserId" = p."OwnerUserId" AND signer."UserId" = owner."UserId"
              AND signer.root <> owner.root
              AND signer."Id" = (
                  SELECT min(value) FROM json_each_text(convert_from(k."Body", 'UTF8')::json)
                  WHERE key = 'deviceId' HAVING count(*) = 1
              );
            """);
    }

    /// <inheritdoc />
    protected override void Down(MigrationBuilder migrationBuilder)
    {
    }
}
