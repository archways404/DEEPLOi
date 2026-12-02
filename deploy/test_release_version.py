import unittest

import release_version


class ReleaseVersionTest(unittest.TestCase):
    def test_numbers_development_builds_from_the_source_version(self):
        self.assertEqual(release_version.development_version("1.0.0", "42"), "1.0.0-dev.42")
        self.assertEqual(release_version.development_version("2.0.0-rc.1", "43"), "2.0.0-dev.43")
        with self.assertRaises(ValueError):
            release_version.development_version("1.0.0", "01")

    def test_reads_stable_and_candidate_versions(self):
        for version in ("1.2.3", "2.0.0-rc.1"):
            with self.subTest(version=version):
                self.assertEqual(release_version.pull_request_version(f"## Release\r\nRelease version: {version}"), version)

    def test_rejects_missing_duplicate_and_unusable_versions(self):
        for body in (None, "Release version:", "Release version: 01.2.3",
                     "Release version: 1.2.3; something", "Release version: 1.2.3\nRelease version: 1.2.4"):
            with self.subTest(body=body):
                with self.assertRaises(ValueError):
                    release_version.pull_request_version(body)

    def test_takes_version_only_from_the_matching_merged_release(self):
        release = {
            "body": "Release version: 1.2.3",
            "head": {"ref": "dev", "repo": {"full_name": "example/deplj"}},
            "base": {"ref": "main"},
            "merged_at": "2026-12-01",
            "merge_commit_sha": "release-commit",
        }
        other = {**release, "head": {"ref": "dev", "repo": {"full_name": "fork/deplj"}}}
        self.assertEqual(release_version.merged_version([other, release], "release-commit", "Example/DEPLj"), "1.2.3")
        self.assertEqual(release_version.merged_version([other], "release-commit", "example/deplj"), "")
        self.assertEqual(release_version.merged_version([release], "unrelated-commit", "example/deplj"), "")
        self.assertEqual(release_version.merged_version([{**release, "merged_at": None}], "release-commit", "example/deplj"), "")


if __name__ == "__main__":
    unittest.main()
