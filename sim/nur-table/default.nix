{ pkgs }:
{
  alpha = pkgs.runCommand "alpha-1.0" { meta.description = "Alpha package"; } "mkdir -p $out";
  beta = pkgs.runCommand "beta-2.0" { meta.description = "Beta package"; } "mkdir -p $out";
}
